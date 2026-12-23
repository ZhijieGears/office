//! Workbooks of Excel 5 to 2003 ([MS-XLS]). The stream they are in is held in memory: it goes back and forth between its sheets and their texts.

use std::collections::HashSet;
use std::io::{Read, Seek, SeekFrom};

use encoding_rs::Encoding;

use super::xlsb::{error, f64_at, short, text_slot, u16_at, u32_at, wide};
use super::{Common, Line, Merged, Pick, ReadOptions, Sheet, Slot};
use crate::compound::Compound;
use crate::error::{Error, Limit};
use crate::kind::{BARE, Kind};

/// Numbers of records ([MS-XLS] 2.3).
mod record {
    pub const FORMULA: u16 = 0x06;
    /// The same, as older programs number it.
    pub const FORMULA_3: u16 = 0x206;
    pub const FORMULA_4: u16 = 0x406;
    pub const END: u16 = 0x0A;
    pub const FROM_1904: u16 = 0x22;
    pub const LOCKED: u16 = 0x2F;
    pub const CONTINUE: u16 = 0x3C;
    pub const LETTERS: u16 = 0x42;
    pub const COLUMN: u16 = 0x7D;
    pub const SHEET: u16 = 0x85;
    pub const SHORTS: u16 = 0xBD;
    pub const RICH: u16 = 0xD6;
    pub const LOOK: u16 = 0xE0;
    pub const MERGED: u16 = 0xE5;
    pub const TEXTS: u16 = 0xFC;
    pub const SHARED: u16 = 0xFD;
    pub const NUMBER: u16 = 0x203;
    pub const TEXT: u16 = 0x204;
    pub const BOOL: u16 = 0x205;
    pub const RESULT: u16 = 0x207;
    pub const ROW: u16 = 0x208;
    pub const SHORT: u16 = 0x27E;
    pub const FORMAT: u16 = 0x41E;
    pub const BEGIN: u16 = 0x809;
}

/// Where a cell is, row before column, and where its record stands.
type Place = (u32, u32);

#[derive(Debug)]
pub(crate) struct Old<R> {
    file: R,
    bytes: Vec<u8>,
    /// Written by Excel 97 or later, with letters of two bytes.
    new: bool,
    encoding: &'static Encoding,
    pub(super) common: Common,
    /// Where each sheet begins.
    starts: Vec<u32>,
    cells: Vec<Place>,
    next: usize,
    hidden: HashSet<u16>,
    most_columns: usize,
}

/// A record: its number and where what is in it stands.
struct Records<'b> {
    bytes: &'b [u8],
    at: usize,
}

impl<'b> Iterator for Records<'b> {
    type Item = (u16, usize, &'b [u8]);

    fn next(&mut self) -> Option<Self::Item> {
        let from = self.at + 4;
        let kind = u16_at(self.bytes, self.at)?;
        let len = usize::from(u16_at(self.bytes, self.at + 2)?);
        // The last record of a file that was cut off is as long as it is.
        let to = (from + len).min(self.bytes.len());
        self.at = from + len;
        Some((kind, from, self.bytes.get(from..to)?))
    }
}

impl<R: Read + Seek> Old<R> {
    pub fn open(mut file: R, options: &ReadOptions) -> Result<Self, Error> {
        let limits = &options.limits;
        let most = limits.unpacked.min(u64::from(u32::MAX));
        let mut first = [0; 2];
        file.seek(SeekFrom::Start(0))?;
        file.read_exact(&mut first)?;
        let bytes = if first == BARE {
            file.seek(SeekFrom::Start(0))?;
            let mut bytes = Vec::new();
            file.by_ref().take(most + 1).read_to_end(&mut bytes)?;
            if bytes.len() as u64 > most {
                return Err(Error::TooLarge(Limit::Unpacked));
            }
            Some(bytes)
        } else {
            let mut compound = Compound::open(&mut file)?;
            match compound.stream("Workbook", most)? {
                Some(bytes) => Some(bytes),
                None => compound.stream("Book", most)?,
            }
        };
        let bytes = bytes.ok_or_else(|| Error::damaged("Workbook"))?;
        let version = Records {
            bytes: &bytes,
            at: 0,
        }
        .next()
        .filter(|(kind, ..)| *kind == record::BEGIN)
        .and_then(|(.., b)| u16_at(b, 0));
        let new = match version {
            Some(0x0600) => true,
            Some(0x0500) => false,
            _ => return Err(Error::damaged("Workbook")),
        };
        let mut book = Self {
            file,
            bytes,
            new,
            encoding: encoding_rs::WINDOWS_1252,
            common: Common {
                kind: Kind::Xls,
                ..Common::default()
            },
            starts: Vec::new(),
            cells: Vec::new(),
            next: 0,
            hidden: HashSet::new(),
            most_columns: limits.columns,
        };
        book.globals(limits.texts)?;
        book.go(&options.sheet)?;
        Ok(book)
    }

    fn globals(&mut self, most: usize) -> Result<(), Error> {
        let broken = || Error::damaged("Workbook");
        let bytes = std::mem::take(&mut self.bytes);
        let records = Records {
            bytes: &bytes,
            at: 0,
        };
        for (kind, from, inside) in records {
            match kind {
                record::END => break,
                record::LOCKED => return Err(Error::WrongKind(Kind::Locked)),
                record::FROM_1904 => {
                    self.common.shared.from_1904 = u16_at(inside, 0) == Some(1);
                }
                record::LETTERS => {
                    self.encoding = page(u16_at(inside, 0).unwrap_or(1252));
                }
                record::FORMAT => {
                    let id = u32::from(u16_at(inside, 0).ok_or_else(broken)?);
                    let len = if self.new { 2 } else { 1 };
                    let code = self.text(inside, 2, len).ok_or_else(broken)?;
                    self.common.shared.add_format(id, code);
                }
                record::LOOK => {
                    let format = u16_at(inside, 2).ok_or_else(broken)?;
                    self.common.shared.add_style(u32::from(format));
                }
                record::SHEET => {
                    let start = u32_at(inside, 0).ok_or_else(broken)?;
                    // Not charts and macros.
                    if inside.get(5) == Some(&0) {
                        let name = self.text(inside, 6, 1).ok_or_else(broken)?;
                        let hidden = inside.get(4).is_some_and(|b| b & 3 != 0);
                        self.common.sheets.push(Sheet { name, hidden });
                        self.starts.push(start);
                    }
                }
                record::TEXTS => {
                    let texts = &mut self.common.shared.texts;
                    let mut cut = Cut {
                        bytes: &bytes,
                        at: from,
                        end: from + inside.len(),
                    };
                    cut.skip(8).ok_or_else(broken)?;
                    while let Some(()) = cut.text(&mut texts.all) {
                        texts.ends.push(texts.all.len() as u32);
                        if texts.all.len() + texts.ends.len() * 4 > most.min(u32::MAX as usize) {
                            return Err(Error::TooLarge(Limit::Texts));
                        }
                    }
                }
                _ => {}
            }
        }
        self.bytes = bytes;
        Ok(())
    }

    /// A text behind the number of its letters, which takes `len` bytes.
    fn text(&self, bytes: &[u8], at: usize, len: usize) -> Option<String> {
        let letters = if len == 1 {
            usize::from(*bytes.get(at)?)
        } else {
            usize::from(u16_at(bytes, at)?)
        };
        let at = at + len;
        let mut out = String::new();
        if !self.new {
            let end = bytes.len().min(at + letters);
            let (text, _) = self
                .encoding
                .decode_without_bom_handling(bytes.get(at..end)?);
            return Some(text.into_owned());
        }
        if letters == 0 {
            return Some(out);
        }
        let double = bytes.get(at)? & 1 != 0;
        let from = at + 1;
        let end = bytes.len().min(from + letters * (1 + usize::from(double)));
        let inside = bytes.get(from..end)?;
        if double {
            wide(inside, &mut out);
        } else {
            out.extend(inside.iter().map(|b| char::from(*b)));
        }
        Some(out)
    }

    /// Goes through a sheet once to find its cells, which some programs write in any order.
    pub fn go(&mut self, pick: &Pick) -> Result<(), Error> {
        let broken = || Error::damaged("Workbook");
        let at = self.common.find(pick)?;
        self.common.open(at);
        self.cells.clear();
        self.hidden.clear();
        self.next = 0;
        let start = self.starts.get(at).copied().ok_or(Error::NoSheet)?;
        let mut records = Records {
            bytes: &self.bytes,
            at: start as usize,
        };
        let begins = records
            .next()
            .is_some_and(|(kind, ..)| kind == record::BEGIN);
        if !begins {
            return Err(broken());
        }
        // A chart in a sheet is a sheet within it.
        let mut deep = 0;
        for (kind, from, inside) in records {
            match kind {
                record::BEGIN => deep += 1,
                record::END if deep == 0 => break,
                record::END => deep -= 1,
                _ if deep > 0 => {}
                record::FORMULA
                | record::FORMULA_3
                | record::FORMULA_4
                | record::SHORTS
                | record::RICH
                | record::SHARED
                | record::NUMBER
                | record::TEXT
                | record::BOOL
                | record::SHORT => {
                    let row = u32::from(u16_at(inside, 0).ok_or_else(broken)?);
                    let column = u32::from(u16_at(inside, 2).ok_or_else(broken)?);
                    self.cells.push((row << 16 | column, from as u32 - 4));
                }
                record::ROW => {
                    if inside.get(12).is_some_and(|b| b & 0x20 != 0) {
                        self.hidden.extend(u16_at(inside, 0));
                    }
                }
                record::COLUMN => {
                    let n = |at| u16_at(inside, at).map(u32::from);
                    if let (Some(from), Some(to), Some(look)) = (n(0), n(2), n(8))
                        && look & 1 != 0
                    {
                        self.common.hide(from, to);
                    }
                }
                record::MERGED => {
                    let numbers = inside.get(2..).unwrap_or_default().as_chunks::<8>().0;
                    for m in numbers {
                        let n = |at| u16_at(m, at).map_or(0, u32::from);
                        self.common.merged.push(Merged {
                            rows: (n(0) + 1, n(2) + 1),
                            columns: (n(4), n(6)),
                        });
                    }
                }
                _ => {}
            }
        }
        if !self.cells.is_sorted_by_key(|(place, _)| *place) {
            self.cells.sort_by_key(|(place, _)| *place);
        }
        Ok(())
    }

    pub fn next(&mut self, line: &mut Line) -> Result<bool, Error> {
        line.clear();
        let Some((place, _)) = self.cells.get(self.next) else {
            return Ok(false);
        };
        let row = place >> 16;
        while let Some((place, at)) = self.cells.get(self.next).copied() {
            if place >> 16 != row {
                break;
            }
            self.next += 1;
            self.cell(at as usize, line)
                .ok_or_else(|| Error::damaged("Workbook"))?;
            if line.slots.len() > self.most_columns {
                return Err(Error::TooLarge(Limit::Columns));
            }
        }
        line.is(row, self.hidden.contains(&(row as u16)));
        Ok(true)
    }

    fn cell(&self, at: usize, line: &mut Line) -> Option<()> {
        let mut records = Records {
            bytes: &self.bytes,
            at,
        };
        let (kind, _, inside) = records.next()?;
        let column = usize::from(u16_at(inside, 2)?);
        let style = u32::from(u16_at(inside, 4)?);
        let shared = &self.common.shared;
        let slot = match kind {
            record::SHARED => {
                let n = u32_at(inside, 6)?;
                shared.texts.get(n)?;
                Slot::Shared(n)
            }
            record::TEXT | record::RICH => text_slot(line, &self.text(inside, 6, 2)?, false),
            record::NUMBER => shared.slot(f64_at(inside, 6)?, style, line),
            record::SHORT => shared.slot(short(u32_at(inside, 6)?), style, line),
            record::SHORTS => {
                let all = inside.get(4..)?.as_chunks::<6>().0;
                for (n, one) in all.iter().enumerate() {
                    let style = u32::from(u16_at(one, 0)?);
                    let slot = shared.slot(short(u32_at(one, 2)?), style, line);
                    line.put(column + n, slot, style);
                }
                return Some(());
            }
            record::BOOL => {
                let (value, wrong) = (*inside.get(6)?, *inside.get(7)?);
                if wrong == 0 {
                    Slot::Bool(value != 0)
                } else {
                    text_slot(line, error(value), true)
                }
            }
            // A formula has its value in front; a text has a record of its own behind.
            _ => match (inside.get(6)?, inside.get(8)?, inside.get(12..14)?) {
                (0, _, [0xFF, 0xFF]) => {
                    let result = records
                        .take(3)
                        .take_while(|(kind, ..)| !matches!(*kind, record::FORMULA | record::ROW))
                        .find(|(kind, ..)| *kind == record::RESULT);
                    let text = result.and_then(|(_, at, inside)| {
                        if !self.new {
                            return self.text(inside, 0, 2);
                        }
                        // A long one goes on in the records behind.
                        let (bytes, end) = (&self.bytes, at + inside.len());
                        let mut text = String::new();
                        Cut { bytes, at, end }.text(&mut text);
                        Some(text)
                    });
                    text_slot(line, &text.unwrap_or_default(), false)
                }
                (1, value, [0xFF, 0xFF]) => Slot::Bool(*value != 0),
                (2, value, [0xFF, 0xFF]) => text_slot(line, error(*value), true),
                (_, _, [0xFF, 0xFF]) => Slot::Empty,
                _ => shared.slot(f64_at(inside, 6)?, style, line),
            },
        };
        if !matches!(slot, Slot::Empty) {
            line.put(column, slot, style);
        }
        Some(())
    }

    pub fn into_file(self) -> R {
        self.file
    }
}

/// The shared texts, which are cut wherever a record is full.
struct Cut<'b> {
    bytes: &'b [u8],
    at: usize,
    end: usize,
}

impl Cut<'_> {
    /// Goes on in the record behind, if this one is at its end.
    fn more(&mut self) -> Option<()> {
        while self.at >= self.end {
            let mut records = Records {
                bytes: self.bytes,
                at: self.end,
            };
            let (kind, from, inside) = records.next()?;
            if kind != record::CONTINUE {
                return None;
            }
            (self.at, self.end) = (from, from + inside.len());
        }
        Some(())
    }

    fn byte(&mut self) -> Option<u8> {
        self.more()?;
        let b = self.bytes.get(self.at).copied();
        self.at += 1;
        b
    }

    fn number(&mut self, bytes: u32) -> Option<u32> {
        (0..bytes).try_fold(0, |n, i| Some(n | u32::from(self.byte()?) << (8 * i)))
    }

    fn skip(&mut self, mut bytes: usize) -> Option<()> {
        while bytes > 0 {
            self.more()?;
            let some = bytes.min(self.end - self.at);
            self.at += some;
            bytes -= some;
        }
        Some(())
    }

    fn text(&mut self, out: &mut String) -> Option<()> {
        let mut letters = self.number(2)? as usize;
        let mut look = self.byte()?;
        let runs = if look & 8 != 0 {
            self.number(2)? as usize
        } else {
            0
        };
        let spoken = if look & 4 != 0 {
            self.number(4)? as usize
        } else {
            0
        };
        while letters > 0 {
            if self.at >= self.end {
                self.more()?;
                // What goes on may be written in the other way.
                look = self.byte()?;
            }
            let each = 1 + usize::from(look & 1);
            let some = letters.min((self.end - self.at) / each);
            let inside = self.bytes.get(self.at..self.at + some * each)?;
            if each == 2 {
                wide(inside, out);
            } else {
                out.extend(inside.iter().map(|b| char::from(*b)));
            }
            self.at += some * each;
            letters -= some;
            if some == 0 {
                // Half a letter at the end of a record.
                self.at = self.end;
            }
        }
        self.skip(runs * 4 + spoken)
    }
}

/// The encoding of a code page of Windows.
fn page(n: u16) -> &'static Encoding {
    let name = match n {
        932 => "shift_jis".to_owned(),
        936 => "gbk".to_owned(),
        949 => "euc-kr".to_owned(),
        950 => "big5".to_owned(),
        10000 | 32768 => "macintosh".to_owned(),
        10007 => "x-mac-cyrillic".to_owned(),
        _ => format!("windows-{n}"),
    };
    Encoding::for_label(name.as_bytes()).unwrap_or(encoding_rs::WINDOWS_1252)
}
