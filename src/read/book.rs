//! Excel workbooks, one sheet at a time.

use std::io::{Read, Seek};

use super::{Line, Merged, Pick, ReadOptions, Sheet, Slot, Texts};
use crate::date::{self, Shows, When};
use crate::error::{Error, Limit};
use crate::kind::{self, Kind};
use crate::number;
use crate::package;
use crate::scan::{Scan, Token};
use crate::xml::{self, digits};
use crate::zip::{Directory, Stream};

/// What all sheets of a workbook share.
#[derive(Debug, Default)]
pub(crate) struct Shared {
    pub(super) texts: Texts,
    /// By the number a cell gives: its format.
    styles: Vec<Style>,
    formats: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default)]
struct Style {
    shows: Shows,
    /// The number of a built-in format, or the place in `formats` behind [`OWN`].
    format: u32,
}

const OWN: u32 = 1 << 31;

impl Shared {
    fn shows(&self, style: u32) -> Shows {
        self.styles
            .get(style as usize)
            .map_or(Shows::Number, |s| s.shows)
    }

    pub(super) fn format(&self, style: u32) -> &str {
        match self.styles.get(style as usize) {
            Some(s) if s.format >= OWN => self
                .formats
                .get((s.format - OWN) as usize)
                .map_or("", String::as_str),
            Some(s) => date::builtin(s.format).0,
            None => "",
        }
    }
}

#[derive(Debug)]
pub(crate) struct Book<R> {
    pub(super) scan: Scan<R>,
    directory: Directory,
    pub(super) sheets: Vec<Sheet>,
    parts: Vec<String>,
    pub(super) current: usize,
    pub(super) shared: Shared,
    pub(super) merged: Vec<Merged>,
    from_1904: bool,
    /// Number of the row read last.
    row: u32,
    value: String,
    most_columns: usize,
    most_merged: usize,
}

impl<R: Read + Seek> Book<R> {
    pub fn open(mut file: R, options: &ReadOptions) -> Result<Self, Error> {
        let limits = &options.limits;
        let directory = Directory::read(&mut file, kind::PARTS)?;
        let mut scan = Scan::new(Stream::new(file, limits.unpacked), limits.cell);
        let kind = kind::of_archive(&mut scan, &directory)?;
        if !matches!(kind, Kind::Xlsx | Kind::Xlsm | Kind::Xltx | Kind::Xltm) {
            return Err(Error::WrongKind(kind));
        }
        let main = package::main_part(&mut scan, &directory)?.ok_or_else(|| Error::damaged(""))?;
        let relations = package::relations(&mut scan, &directory, &main)?;
        let mut book = Self {
            scan,
            directory,
            sheets: Vec::new(),
            parts: Vec::new(),
            current: 0,
            shared: Shared::default(),
            merged: Vec::new(),
            from_1904: false,
            row: 0,
            value: String::new(),
            most_columns: limits.columns,
            most_merged: usize::try_from(limits.rows).unwrap_or(usize::MAX),
        };
        for (name, id, hidden) in book.names(&main)? {
            // A sheet that is a chart has another kind of relation.
            let part = relations
                .iter()
                .find(|r| r.id == id && r.kind == "worksheet" && !r.outside);
            if let Some(part) = part {
                book.sheets.push(Sheet { name, hidden });
                book.parts.push(part.target.clone());
            }
        }
        let of = |kind: &str| relations.iter().find(|r| r.kind == kind && !r.outside);
        if let Some(part) = of("styles") {
            book.styles(&part.target)?;
        }
        if let Some(part) = of("sharedStrings") {
            book.texts(&part.target, limits.texts)?;
        }
        book.go(&options.sheet)?;
        Ok(book)
    }

    fn names(&mut self, main: &str) -> Result<Vec<(String, String, bool)>, Error> {
        let entry = self.directory.find(main);
        self.scan.open(entry.ok_or_else(|| Error::damaged(main))?)?;
        let mut all = Vec::new();
        loop {
            match self.scan.next()? {
                Token::Tag => {
                    let tag = self.scan.tag();
                    match tag.local() {
                        b"workbookPr" if !tag.closes() => {
                            self.from_1904 = tag.yes(b"date1904", false);
                        }
                        b"sheet" if !tag.closes() => {
                            let (Some(name), Some(id)) = (tag.text(b"name"), tag.text(b"id"))
                            else {
                                return Err(self.scan.stream.damaged());
                            };
                            let seen = matches!(tag.get(b"state"), None | Some(b"visible"));
                            all.push((name, id, !seen));
                        }
                        _ => {}
                    }
                }
                Token::End => return Ok(all),
                Token::Text | Token::Raw => {}
            }
        }
    }

    fn styles(&mut self, part: &str) -> Result<(), Error> {
        let Some(entry) = self.directory.find(part) else {
            return Ok(());
        };
        self.scan.open(entry)?;
        let mut own: Vec<(u32, u32, Shows)> = Vec::new();
        let mut inside = false;
        loop {
            match self.scan.next()? {
                Token::Tag => {
                    let tag = self.scan.tag();
                    match tag.local() {
                        b"cellXfs" => inside = !tag.closes(),
                        b"numFmt" if !tag.closes() => {
                            if let (Some(id), Some(code)) =
                                (tag.number(b"numFmtId"), tag.text(b"formatCode"))
                            {
                                let at = OWN + self.shared.formats.len() as u32;
                                own.push((id, at, date::shows(&code)));
                                self.shared.formats.push(code);
                            }
                        }
                        b"xf" if inside && !tag.closes() => {
                            let id = tag.number(b"numFmtId").unwrap_or(0);
                            let style = own.iter().find(|(n, _, _)| *n == id).map_or_else(
                                || Style {
                                    shows: date::builtin(id).1,
                                    format: id,
                                },
                                |(_, format, shows)| Style {
                                    shows: *shows,
                                    format: *format,
                                },
                            );
                            self.shared.styles.push(style);
                        }
                        _ => {}
                    }
                }
                Token::End => return Ok(()),
                Token::Text | Token::Raw => {}
            }
        }
    }

    fn texts(&mut self, part: &str, most: usize) -> Result<(), Error> {
        let Some(entry) = self.directory.find(part) else {
            return Ok(());
        };
        self.scan.open(entry)?;
        let texts = &mut self.shared.texts;
        // The places are kept as four bytes each.
        let most = most.min(u32::MAX as usize);
        let mut wanted = false;
        let mut from = 0;
        loop {
            match self.scan.next()? {
                Token::Tag => {
                    let tag = self.scan.tag();
                    match (tag.local(), tag.closes()) {
                        (b"t", closes) => wanted = !closes && !tag.empty(),
                        // How a text is read aloud, over the text itself.
                        (b"rPh", false) => self.scan.skip()?,
                        (b"si", closes) if closes || tag.empty() => {
                            characters(&mut texts.all, from);
                            from = texts.all.len();
                            texts.ends.push(from as u32);
                            if from + texts.ends.len() * 4 > most {
                                return Err(Error::TooLarge(Limit::Texts));
                            }
                        }
                        _ => {}
                    }
                }
                Token::Text if wanted => {
                    if !xml::unescape(self.scan.bytes(), &mut texts.all) {
                        return Err(self.scan.stream.damaged());
                    }
                }
                Token::Raw if wanted => {
                    let text = std::str::from_utf8(self.scan.bytes());
                    texts
                        .all
                        .push_str(text.map_err(|_| Error::damaged(self.scan.stream.name()))?);
                }
                Token::Text | Token::Raw => {}
                Token::End => return Ok(()),
            }
        }
    }

    /// Opens a sheet at its beginning.
    pub fn go(&mut self, pick: &Pick) -> Result<(), Error> {
        let at = match pick {
            Pick::First => self.sheets.iter().position(|s| !s.hidden),
            Pick::At(n) => Some(*n),
            Pick::Name(name) => {
                let name = name.to_lowercase();
                self.sheets
                    .iter()
                    .position(|s| s.name.to_lowercase() == name)
            }
        };
        let at = at
            .filter(|at| *at < self.parts.len())
            .ok_or(Error::NoSheet)?;
        let part = self.parts.get(at).map_or("", String::as_str);
        let entry = self.directory.find(part);
        self.scan.open(entry.ok_or_else(|| Error::damaged(part))?)?;
        self.current = at;
        self.row = 0;
        self.merged.clear();
        Ok(())
    }

    pub fn next(&mut self, line: &mut Line) -> Result<bool, Error> {
        loop {
            match self.scan.next()? {
                Token::Tag => {
                    let tag = self.scan.tag();
                    if tag.closes() {
                        continue;
                    }
                    match tag.local() {
                        b"row" => {
                            let number = tag.number(b"r").unwrap_or(self.row + 1);
                            self.row = number;
                            if tag.empty() {
                                continue;
                            }
                            line.clear();
                            line.number = u64::from(number);
                            line.line = line.number;
                            line.hidden = tag.yes(b"hidden", false);
                            self.cells(line)?;
                            if !line.slots.is_empty() {
                                return Ok(true);
                            }
                        }
                        b"mergeCell" => {
                            let merged = tag.get(b"ref").and_then(area);
                            self.merged
                                .push(merged.ok_or_else(|| self.scan.stream.damaged())?);
                            if self.merged.len() > self.most_merged {
                                return Err(Error::TooLarge(Limit::Rows));
                            }
                        }
                        _ => {}
                    }
                }
                Token::End => return Ok(false),
                Token::Text | Token::Raw => {}
            }
        }
    }

    fn cells(&mut self, line: &mut Line) -> Result<(), Error> {
        let mut next = 0;
        loop {
            if let Some((head, len)) = Head::usual(self.scan.rest()) {
                self.scan.pass(len);
                next = head.column + 1;
                if !head.empty {
                    self.cell(line, head)?;
                }
                continue;
            }
            match self.scan.next()? {
                Token::Tag => {
                    let tag = self.scan.tag();
                    match (tag.local(), tag.closes()) {
                        (b"c", false) => {
                            let mut head = Head {
                                column: next,
                                kind: Holds::Number,
                                style: 0,
                                empty: tag.empty(),
                            };
                            for (name, value) in tag.attributes() {
                                match name {
                                    b"r" => {
                                        head.column = letters(value)
                                            .ok_or_else(|| self.scan.stream.damaged())?
                                            .0;
                                    }
                                    b"t" => head.kind = Holds::of(value),
                                    b"s" => head.style = digits(value).unwrap_or(0),
                                    _ => {}
                                }
                            }
                            next = head.column + 1;
                            if !head.empty {
                                self.cell(line, head)?;
                            }
                        }
                        (b"row", true) => return Ok(()),
                        _ => {}
                    }
                }
                Token::Text | Token::Raw => {}
                Token::End => return Err(self.scan.stream.damaged()),
            }
        }
    }

    fn cell(&mut self, line: &mut Line, head: Head) -> Result<(), Error> {
        let Head {
            column,
            kind,
            style,
            empty: _,
        } = head;
        self.value.clear();
        // As nearly every program writes it; anything else is read tag by tag.
        let plain = match kind {
            Holds::Text => self.scan.between(b"<is><t>", b"</t></is></c>"),
            Holds::Number | Holds::Shared | Holds::Bool | Holds::Error | Holds::Date => {
                self.scan.between(b"<v>", b"</v></c>")
            }
        };
        if plain && !xml::unescape(self.scan.bytes(), &mut self.value) {
            return Err(self.scan.stream.damaged());
        }
        let mut wanted = false;
        loop {
            if plain {
                break;
            }
            match self.scan.next()? {
                Token::Tag => {
                    let tag = self.scan.tag();
                    match (tag.local(), tag.closes()) {
                        (b"v" | b"t", closes) => wanted = !closes && !tag.empty(),
                        (b"rPh", false) => self.scan.skip()?,
                        (b"c", true) => break,
                        _ => {}
                    }
                }
                Token::Text if wanted => {
                    if !xml::unescape(self.scan.bytes(), &mut self.value) {
                        return Err(self.scan.stream.damaged());
                    }
                }
                Token::Raw if wanted => {
                    let text = std::str::from_utf8(self.scan.bytes());
                    let text = text.map_err(|_| Error::damaged(self.scan.stream.name()))?;
                    self.value.push_str(text);
                }
                Token::Text | Token::Raw => {}
                Token::End => return Err(self.scan.stream.damaged()),
            }
        }
        if self.value.is_empty() {
            return Ok(());
        }
        if column >= self.most_columns {
            return Err(Error::TooLarge(Limit::Columns));
        }
        if line.text.len() + self.value.len() > u32::MAX as usize {
            return Err(Error::TooLarge(Limit::Cell));
        }
        let from = line.text.len();
        let slot = match kind {
            Holds::Shared => digits(self.value.trim().as_bytes())
                .filter(|n| (*n as usize) < self.shared.texts.ends.len())
                .map(Slot::Shared)
                .ok_or_else(|| self.scan.stream.damaged())?,
            Holds::Text => {
                line.text.push_str(&self.value);
                characters(&mut line.text, from);
                let (a, b) = line.since(from);
                Slot::Text(a, b)
            }
            Holds::Error => {
                line.text.push_str(&self.value);
                let (a, b) = line.since(from);
                Slot::Error(a, b)
            }
            Holds::Bool => Slot::Bool(matches!(self.value.trim(), "1" | "true")),
            Holds::Date => self.iso(line, from),
            Holds::Number => {
                let shows = self.shared.shows(style);
                let day = (shows != Shows::Number)
                    .then(|| self.value.trim().parse().ok())
                    .flatten()
                    .and_then(|value| date::when(value, shows, self.from_1904));
                match day {
                    Some(When::Day(day)) => Slot::Date(day),
                    Some(When::Moment(at)) => Slot::DateTime(at),
                    Some(When::Time(at)) => Slot::Time(at),
                    Some(When::Lasting(long)) => Slot::Duration(long),
                    None => {
                        if !number::plain(&self.value, &mut line.text) {
                            return Err(self.scan.stream.damaged());
                        }
                        let (a, b) = line.since(from);
                        Slot::Number(a, b)
                    }
                }
            }
        };
        line.put(column, slot, style);
        Ok(())
    }

    /// A day written out, which few programs do; text where it is none.
    fn iso(&self, line: &mut Line, from: usize) -> Slot {
        let text = self.value.trim().trim_end_matches('Z');
        if let Ok(day) = text.parse()
            && !text.contains('T')
        {
            return Slot::Date(day);
        }
        if let Ok(at) = text.parse() {
            return Slot::DateTime(at);
        }
        if let Ok(at) = text.parse() {
            return Slot::Time(at);
        }
        line.text.push_str(&self.value);
        let (a, b) = line.since(from);
        Slot::Text(a, b)
    }
}

/// What the tag of a cell says.
#[derive(Clone, Copy, Debug)]
struct Head {
    column: usize,
    kind: Holds,
    style: u32,
    empty: bool,
}

impl Head {
    /// Reads the tag as nearly every program writes it, `<c r="B2" s="1" t="s">`, in one go, and gives its length. None where it is
    /// written otherwise, or not all there yet.
    fn usual(bytes: &[u8]) -> Option<(Self, usize)> {
        let rest = bytes.strip_prefix(b"<c r=\"")?;
        let (column, mut rest) = letters(rest)?;
        while let [b'0'..=b'9', more @ ..] = rest {
            rest = more;
        }
        rest = rest.strip_prefix(b"\"")?;
        let mut head = Self {
            column,
            kind: Holds::Number,
            style: 0,
            empty: false,
        };
        loop {
            match rest {
                [b'>', more @ ..] => {
                    rest = more;
                    break;
                }
                [b'/', b'>', more @ ..] => {
                    head.empty = true;
                    rest = more;
                    break;
                }
                [b' ', b's', b'=', b'"', more @ ..] => {
                    rest = more;
                    while let [b @ b'0'..=b'9', more @ ..] = rest {
                        head.style = head
                            .style
                            .checked_mul(10)?
                            .checked_add(u32::from(b - b'0'))?;
                        rest = more;
                    }
                    rest = rest.strip_prefix(b"\"")?;
                }
                [b' ', b't', b'=', b'"', more @ ..] => {
                    let end = more.iter().take(12).position(|b| *b == b'"')?;
                    head.kind = Holds::of(more.get(..end)?);
                    rest = more.get(end + 1..)?;
                }
                _ => return None,
            }
        }
        Some((head, bytes.len() - rest.len()))
    }
}

/// What the type of a cell says it holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Holds {
    Number,
    Shared,
    Text,
    Bool,
    Error,
    Date,
}

impl Holds {
    fn of(kind: &[u8]) -> Self {
        match kind {
            b"s" => Self::Shared,
            b"str" | b"inlineStr" => Self::Text,
            b"b" => Self::Bool,
            b"e" => Self::Error,
            b"d" => Self::Date,
            _ => Self::Number,
        }
    }
}

/// The column the letters in front of a reference mean, from 0, and what is behind them.
pub(crate) fn letters(text: &[u8]) -> Option<(usize, &[u8])> {
    let mut column = 0;
    let mut at = 0;
    for b in text {
        let b = b.to_ascii_uppercase();
        if !b.is_ascii_uppercase() {
            break;
        }
        column = column * 26 + usize::from(b - b'A') + 1;
        at += 1;
        if column > 16_384 {
            return None;
        }
    }
    Some((column.checked_sub(1)?, text.get(at..)?))
}

fn area(text: &[u8]) -> Option<Merged> {
    let at = memchr::memchr(b':', text)?;
    let (left, top) = letters(text.get(..at)?)?;
    let (right, bottom) = letters(text.get(at + 1..)?)?;
    Some(Merged {
        rows: (digits(top)?, digits(bottom)?),
        columns: (left as u32, right as u32),
    })
}

/// Characters XML cannot hold are written _x0008_ in a workbook, and _x005F_ stands for the line that would begin one.
fn characters(text: &mut String, from: usize) {
    let Some(new) = text.get(from..) else {
        return;
    };
    if memchr::memmem::find(new.as_bytes(), b"_x").is_none() {
        return;
    }
    let mut out = String::with_capacity(new.len());
    let mut rest = new;
    while let Some(at) = rest.find("_x") {
        out.push_str(rest.get(..at).unwrap_or_default());
        let behind = rest.get(at..).unwrap_or_default();
        let code = behind
            .get(2..6)
            .filter(|_| behind.get(6..7) == Some("_"))
            .filter(|c| c.bytes().all(|b| b.is_ascii_hexdigit()))
            .and_then(|c| u32::from_str_radix(c, 16).ok())
            .and_then(char::from_u32);
        if let Some(c) = code {
            out.push(c);
            rest = behind.get(7..).unwrap_or_default();
        } else {
            out.push_str("_x");
            rest = behind.get(2..).unwrap_or_default();
        }
    }
    out.push_str(rest);
    text.truncate(from);
    text.push_str(&out);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn references_are_columns_and_rows() {
        assert_eq!(letters(b"A1"), Some((0, &b"1"[..])));
        assert_eq!(letters(b"XFD1048576"), Some((16_383, &b"1048576"[..])));
        assert_eq!(letters(b"XFE1"), None);
        assert_eq!(letters(b"12"), None);
        let merged = area(b"B2:D4").unwrap();
        assert_eq!((merged.rows, merged.columns), ((2, 4), (1, 3)));
    }

    #[test]
    fn characters_xml_cannot_hold_come_back() {
        for (kept, seen) in [
            ("a_x0008_b", "a\u{8}b"),
            ("_x005F_x0041_", "_x0041_"),
            ("_x00zz_", "_x00zz_"),
            ("a_x", "a_x"),
            ("_x中文字符_", "_x中文字符_"),
        ] {
            let mut text = "in front ".to_owned();
            text.push_str(kept);
            characters(&mut text, 9);
            assert_eq!(text, format!("in front {seen}"));
        }
    }
}
