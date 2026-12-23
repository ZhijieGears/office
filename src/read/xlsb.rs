//! Excel workbooks kept in binary ([MS-XLSB]), one sheet at a time.

use std::io::{Read, Seek};

use super::{Common, Line, Merged, Pick, ReadOptions, Sheet, Slot};
use crate::error::{Error, Limit};
use crate::kind::Kind;
use crate::package;
use crate::scan::Scan;
use crate::zip::Directory;

#[derive(Debug)]
pub(crate) struct Binary<R> {
    pub(super) scan: Scan<R>,
    directory: Directory,
    pub(super) common: Common,
    parts: Vec<String>,
    /// Number of the row whose head was read, from 0, and whether people see it.
    row: Option<(u32, bool)>,
    /// The column a cell without one stands in.
    next: usize,
    ahead: bool,
    most_columns: usize,
    /// The bytes of the record being looked at.
    held: Vec<u8>,
}

/// Numbers of records ([MS-XLSB] 2.3).
mod record {
    pub const ROW: u32 = 0;
    pub const BLANK: u32 = 1;
    pub const SHORT: u32 = 11;
    pub const SHORT_LAST: u32 = 18;
    pub const RICH: u32 = 62;
    pub const TEXT: u32 = 19;
    pub const FORMAT: u32 = 44;
    pub const LOOK: u32 = 47;
    pub const COLUMN: u32 = 60;
    pub const PROPERTIES: u32 = 153;
    pub const SHEET: u32 = 156;
    pub const ROWS_END: u32 = 146;
    pub const MERGED: u32 = 176;
    pub const LOOKS: u32 = 617;
    pub const LOOKS_END: u32 = 618;
}

pub(super) fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

pub(super) fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

pub(super) fn f64_at(b: &[u8], at: usize) -> Option<f64> {
    Some(f64::from_le_bytes(b.get(at..at + 8)?.try_into().ok()?))
}

/// Letters of two bytes each.
pub(super) fn wide(bytes: &[u8], out: &mut String) {
    let units = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c));
    out.extend(char::decode_utf16(units).map(|c| c.unwrap_or('\u{FFFD}')));
}

/// A text behind the number of its letters; and where it ends.
fn text(bytes: &[u8], at: usize, out: &mut String) -> Option<usize> {
    let len = u32_at(bytes, at)?;
    if len == u32::MAX {
        return Some(at + 4);
    }
    let end = at + 4 + (len as usize).checked_mul(2)?;
    wide(bytes.get(at + 4..end)?, out);
    Some(end)
}

/// A number in thirty bits ([MS-XLS] 2.5.217).
pub(super) fn short(n: u32) -> f64 {
    let value = if n & 2 != 0 {
        f64::from(n as i32 >> 2)
    } else {
        f64::from_bits(u64::from(n & !3) << 32)
    };
    if n & 1 != 0 { value / 100.0 } else { value }
}

/// What a formula came to instead of a value ([MS-XLS] 2.5.10).
pub(super) fn error(n: u8) -> &'static str {
    match n {
        0x00 => "#NULL!",
        0x07 => "#DIV/0!",
        0x0F => "#VALUE!",
        0x17 => "#REF!",
        0x1D => "#NAME?",
        0x24 => "#NUM!",
        0x2B => "#GETTING_DATA",
        _ => "#N/A",
    }
}

pub(super) fn text_slot(line: &mut Line, text: &str, error: bool) -> Slot {
    let from = line.text.len();
    line.text.push_str(text);
    let (a, b) = line.since(from);
    if text.is_empty() {
        Slot::Empty
    } else if error {
        Slot::Error(a, b)
    } else {
        Slot::Text(a, b)
    }
}

impl<R: Read + Seek> Binary<R> {
    pub fn open(
        mut scan: Scan<R>,
        directory: Directory,
        options: &ReadOptions,
    ) -> Result<Self, Error> {
        let main = package::main_part(&mut scan, &directory)?.ok_or_else(|| Error::damaged(""))?;
        let relations = package::relations(&mut scan, &directory, &main)?;
        let limits = &options.limits;
        let mut book = Self {
            scan,
            directory,
            common: Common {
                kind: Kind::Xlsb,
                ..Common::default()
            },
            parts: Vec::new(),
            row: None,
            next: 0,
            ahead: options.repeat_merged,
            most_columns: limits.columns,
            held: Vec::new(),
        };
        let of = |kind: &str| relations.iter().find(|r| r.kind == kind && !r.outside);
        let mut names = Vec::new();
        book.records(&main, |book, kind, bytes| {
            match kind {
                record::PROPERTIES => {
                    book.common.shared.from_1904 = bytes.first().is_some_and(|b| b & 1 != 0);
                }
                record::SHEET => {
                    let hidden = u32_at(bytes, 0)? != 0;
                    // Early versions of Excel 2007 have four bytes more in front of the names.
                    let (id, name) = [8, 12].into_iter().find_map(|at| {
                        let (mut id, mut name) = (String::new(), String::new());
                        let at = text(bytes, at, &mut id)?;
                        let end = text(bytes, at, &mut name)?;
                        (end == bytes.len()).then_some((id, name))
                    })?;
                    names.push((id, Sheet { name, hidden }));
                }
                _ => {}
            }
            Some(())
        })?;
        for (id, sheet) in names {
            let part = relations
                .iter()
                .find(|r| r.id == id && r.kind == "worksheet" && !r.outside);
            if let Some(part) = part {
                book.common.sheets.push(sheet);
                book.parts.push(part.target.clone());
            }
        }
        if let Some(part) = of("styles") {
            let mut inside = false;
            book.records(&part.target, |book, kind, bytes| {
                match kind {
                    record::LOOKS => inside = true,
                    record::LOOKS_END => inside = false,
                    record::LOOK if inside => {
                        let format = u16_at(bytes, 2)?;
                        book.common.shared.add_style(u32::from(format));
                    }
                    record::FORMAT => {
                        let mut code = String::new();
                        text(bytes, 2, &mut code)?;
                        let id = u32::from(u16_at(bytes, 0)?);
                        book.common.shared.add_format(id, code);
                    }
                    _ => {}
                }
                Some(())
            })?;
        }
        if let Some(part) = of("sharedStrings") {
            let mut full = false;
            let most = limits.texts.min(u32::MAX as usize);
            book.records(&part.target, |book, kind, bytes| {
                if kind == record::TEXT && !full {
                    let texts = &mut book.common.shared.texts;
                    text(bytes, 1, &mut texts.all)?;
                    texts.ends.push(texts.all.len() as u32);
                    full = texts.all.len() + texts.ends.len() * 4 > most;
                }
                Some(())
            })?;
            if full {
                return Err(Error::TooLarge(Limit::Texts));
            }
        }
        book.go(&options.sheet)?;
        Ok(book)
    }

    /// Goes through all records of a part; `each` gives none where one is broken.
    fn records(
        &mut self,
        part: &str,
        mut each: impl FnMut(&mut Self, u32, &[u8]) -> Option<()>,
    ) -> Result<(), Error> {
        let Some(entry) = self.directory.find(part) else {
            return Ok(());
        };
        self.scan.open(entry)?;
        let mut held = Vec::new();
        while let Some(kind) = self.record(&mut held)? {
            each(self, kind, &held).ok_or_else(|| self.scan.stream.damaged())?;
        }
        Ok(())
    }

    /// The next record: its number, and what is in it.
    fn record(&mut self, held: &mut Vec<u8>) -> Result<Option<u32>, Error> {
        let Some(kind) = self.number(2)? else {
            return Ok(None);
        };
        let broken = |s: &Self| s.scan.stream.damaged();
        let len = self.number(4)?.ok_or_else(|| broken(self))?;
        held.clear();
        match self.scan.take(len as usize)? {
            Some(bytes) => held.extend_from_slice(bytes),
            None => return Err(broken(self)),
        }
        Ok(Some(kind))
    }

    /// A number in bytes of seven bits each.
    fn number(&mut self, most: u32) -> Result<Option<u32>, Error> {
        let mut n = 0;
        for i in 0..most {
            let Some([b]) = self.scan.take(1)? else {
                return if i == 0 {
                    Ok(None)
                } else {
                    Err(self.scan.stream.damaged())
                };
            };
            n |= u32::from(b & 0x7F) << (7 * i);
            if b & 0x80 == 0 {
                break;
            }
        }
        // The number of a record keeps the bit that says it goes on.
        Ok(Some(n))
    }

    pub fn go(&mut self, pick: &Pick) -> Result<(), Error> {
        let at = self.common.find(pick)?;
        self.common.open(at);
        self.row = None;
        let part = self.parts.get(at).cloned().unwrap_or_default();
        let ahead = std::mem::take(&mut self.ahead);
        if ahead {
            self.records(&part, |book, kind, bytes| book.beside(kind, bytes))?;
        }
        self.ahead = ahead;
        let entry = self.directory.find(&part);
        self.scan.open(entry.ok_or_else(|| Error::damaged(&part))?)
    }

    fn beside(&mut self, kind: u32, bytes: &[u8]) -> Option<()> {
        // With `ahead` it is all known before the rows.
        if self.ahead {
            return Some(());
        }
        if kind == record::MERGED {
            let row = |at| u32_at(bytes, at).map(|n| n.saturating_add(1));
            // A sheet cannot have more of them than this.
            if self.common.merged.len() < 1 << 20 {
                self.common.merged.push(Merged {
                    rows: (row(0)?, row(4)?),
                    columns: (u32_at(bytes, 8)?, u32_at(bytes, 12)?),
                });
            }
        } else if kind == record::COLUMN && u16_at(bytes, 16)? & 1 != 0 {
            self.common.hide(u32_at(bytes, 0)?, u32_at(bytes, 4)?);
        }
        Some(())
    }

    pub fn next(&mut self, line: &mut Line) -> Result<bool, Error> {
        line.clear();
        let mut held = std::mem::take(&mut self.held);
        let there = self.row(line, &mut held);
        self.held = held;
        there
    }

    fn row(&mut self, line: &mut Line, held: &mut Vec<u8>) -> Result<bool, Error> {
        loop {
            let Some(kind) = self.record(held)? else {
                return Ok(false);
            };
            let broken = |s: &Self| s.scan.stream.damaged();
            match kind {
                record::ROW => {
                    let number = u32_at(held, 0).filter(|n| *n < 1 << 20);
                    let number = number.ok_or_else(|| broken(self))?;
                    let hidden = held.get(11).is_some_and(|b| b & 0x10 != 0);
                    self.next = 0;
                    let before = self.row.replace((number, hidden));
                    if let Some((number, hidden)) = before.filter(|_| !line.slots.is_empty()) {
                        line.is(number, hidden);
                        return Ok(true);
                    }
                }
                record::BLANK..=record::SHORT | 12..=record::SHORT_LAST | record::RICH => {
                    // Outside the rows the same numbers mean other things.
                    if self.row.is_some() {
                        self.cell(kind, held, line)?;
                    }
                }
                record::ROWS_END => {
                    let before = self.row.take().filter(|_| !line.slots.is_empty());
                    if let Some((number, hidden)) = before {
                        line.is(number, hidden);
                        return Ok(true);
                    }
                }
                _ => self
                    .beside(kind, held)
                    .ok_or_else(|| self.scan.stream.damaged())?,
            }
        }
    }

    fn cell(&mut self, kind: u32, bytes: &[u8], line: &mut Line) -> Result<(), Error> {
        let broken = || Error::damaged(self.scan.stream.name());
        // The short ones stand right behind the cell before.
        let brief = (12..=record::SHORT_LAST).contains(&kind);
        let (column, bytes) = if brief {
            (self.next, bytes)
        } else {
            let column = u32_at(bytes, 0).ok_or_else(broken)? as usize;
            (column, bytes.get(4..).unwrap_or_default())
        };
        let style = u32_at(bytes, 0).ok_or_else(broken)? & 0xFF_FFFF;
        let inside = bytes.get(4..).unwrap_or_default();
        self.next = column.saturating_add(1);
        let kind = if brief { kind - 11 } else { kind };
        let slot = match kind {
            2 => {
                let n = u32_at(inside, 0).ok_or_else(broken)?;
                self.common.shared.slot(short(n), style, line)
            }
            3 | 11 => text_slot(line, error(*inside.first().ok_or_else(broken)?), true),
            4 | 10 => Slot::Bool(*inside.first().ok_or_else(broken)? != 0),
            5 | 9 => {
                let n = f64_at(inside, 0).ok_or_else(broken)?;
                self.common.shared.slot(n, style, line)
            }
            6 | 8 | record::RICH => {
                let mut words = String::new();
                let at = usize::from(kind == record::RICH);
                text(inside, at, &mut words).ok_or_else(broken)?;
                text_slot(line, &words, false)
            }
            7 => {
                let n = u32_at(inside, 0).ok_or_else(broken)?;
                if n as usize >= self.common.shared.texts.ends.len() {
                    return Err(broken());
                }
                Slot::Shared(n)
            }
            _ => Slot::Empty,
        };
        if matches!(slot, Slot::Empty) {
            return Ok(());
        }
        if column >= self.most_columns.min(16_384) {
            return Err(Error::TooLarge(Limit::Columns));
        }
        line.put(column, slot, style);
        Ok(())
    }
}
