//! Excel workbooks, one sheet at a time.

use std::collections::HashMap;
use std::io::{Read, Seek};

use super::shared::slot_of;
use super::{Common, Line, Merged, Pick, ReadOptions, Sheet, Slot};
use crate::date::{self, Shows};
use crate::error::{Error, Limit};
use crate::formula::{self, Bit};
use crate::kind::Kind;
use crate::number;
use crate::package::{self, Relations};
use crate::scan::{Scan, Token};
use crate::xml::{self, Whose, digits};
use crate::zip::Directory;

#[derive(Debug)]
pub(crate) struct Book<R> {
    pub(super) scan: Scan<R>,
    pub(super) directory: Directory,
    relations: Relations,
    pub(super) common: Common,
    parts: Vec<String>,
    /// Number of the row read last.
    row: u32,
    value: String,
    most_columns: usize,
    most_merged: usize,
    /// Whether formulas are asked for, and those that others share, by their number.
    formulas: bool,
    masters: HashMap<u32, (u32, usize, Vec<Bit>)>,
    /// Whether merged cells are to be known before the rows.
    ahead: bool,
    /// Bytes of formulas that may still be written out for cells that only name another.
    left: u64,
}

impl<R: Read + Seek> Book<R> {
    pub fn open(
        mut scan: Scan<R>,
        directory: Directory,
        kind: Kind,
        options: &ReadOptions,
    ) -> Result<Self, Error> {
        let limits = &options.limits;
        let main = package::main_part(&mut scan, &directory)?.ok_or_else(|| Error::damaged(""))?;
        let relations = package::relations(&mut scan, &directory, &main)?;
        let mut book = Self {
            scan,
            directory,
            relations: Relations::default(),
            common: Common::default(),
            parts: Vec::new(),
            row: 0,
            value: String::new(),
            most_columns: limits.columns,
            most_merged: usize::try_from(limits.rows).unwrap_or(usize::MAX),
            formulas: options.formulas,
            masters: HashMap::new(),
            ahead: options.repeat_merged,
            left: limits.unpacked,
        };
        book.common.kind = kind;
        for (name, id, hidden) in book.names(&main)? {
            let part = relations.get(&id);
            let part = part.ok_or_else(|| Error::damaged(&main))?;
            // One that is a chart, or a macro, has no rows.
            if part.kind == "worksheet" && !part.outside {
                book.common.sheets.push(Sheet { name, hidden });
                book.parts.push(part.target.clone());
            }
        }
        if let Some(part) = relations.first("styles") {
            book.styles(part)?;
        }
        if let Some(part) = relations.first("sharedStrings") {
            book.texts(part, limits.texts)?;
        }
        book.relations = relations;
        book.go(&options.sheet)?;
        Ok(book)
    }

    fn names(&mut self, main: &str) -> Result<Vec<(String, String, bool)>, Error> {
        let entry = self.directory.find(main);
        self.scan
            .open(entry.ok_or_else(|| Error::damaged(main))?, Whose::Same)?;
        let mut said = false;
        let mut all = Vec::new();
        loop {
            match self.scan.next()? {
                Token::Tag => {
                    let tag = self.scan.tag();
                    match tag.local() {
                        // There may be another further down, among what other programs add.
                        b"workbookPr" if !tag.closes() && !std::mem::replace(&mut said, true) => {
                            self.common.shared.from_1904 = tag.yes(b"date1904", false);
                        }
                        b"sheet" if !tag.closes() => {
                            let (Some(name), Some(id)) = (tag.text(b"name"), tag.text(b"id"))
                            else {
                                return Err(self.scan.stream.damaged());
                            };
                            let state = tag.get(b"state");
                            let hidden = matches!(state, Some(b"hidden" | b"veryHidden"));
                            all.push((name, id, hidden));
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
        self.scan.open(entry, Whose::Same)?;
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
                                self.common.shared.add_format(id, code);
                            }
                        }
                        b"xf" if inside && !tag.closes() => {
                            let id = tag.number(b"numFmtId").unwrap_or(0);
                            self.common.shared.add_style(id);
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
        self.scan.open(entry, Whose::Same)?;
        let texts = &mut self.common.shared.texts;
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
        let at = self.common.find(pick)?;
        self.common.open(at);
        self.row = 0;
        self.masters.clear();
        self.start()?;
        if self.ahead {
            // Merged cells stand behind the rows.
            if self.scan.behind(b"mergeCells")? {
                while self.scan.next()? != Token::End {
                    self.beside()?;
                }
            }
            self.start()?;
        }
        Ok(())
    }

    /// The part of the sheet that is open.
    pub fn part(&self) -> &str {
        let part = self.parts.get(self.common.current);
        part.map_or("", String::as_str)
    }

    /// The first part the workbook has of a kind.
    pub fn related(&self, kind: &str) -> Option<String> {
        self.relations.first(kind).map(str::to_owned)
    }

    fn start(&mut self) -> Result<(), Error> {
        let part = self
            .parts
            .get(self.common.current)
            .map_or("", String::as_str);
        let entry = self.directory.find(part);
        self.scan
            .open(entry.ok_or_else(|| Error::damaged(part))?, Whose::Same)
    }

    /// Takes in what a sheet says besides its rows, from the tag just read.
    fn beside(&mut self) -> Result<(), Error> {
        let tag = self.scan.tag();
        if tag.closes() {
            return Ok(());
        }
        match tag.local() {
            b"mergeCell" => {
                let merged = tag.get(b"ref").and_then(area);
                let merged = merged.ok_or_else(|| self.scan.stream.damaged())?;
                self.common.merged.push(merged);
                if self.common.merged.len() > self.most_merged {
                    return Err(Error::TooLarge(Limit::Rows));
                }
            }
            b"col" if tag.yes(b"hidden", false) || tag.get(b"width") == Some(b"0") => {
                if let (Some(from), Some(to)) = (tag.number(b"min"), tag.number(b"max")) {
                    self.common
                        .hide(from.saturating_sub(1), to.saturating_sub(1));
                }
            }
            _ => {}
        }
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
                            let number = match tag.get(b"r") {
                                Some(r) => digits(r).ok_or_else(|| self.scan.misnamed("row", r))?,
                                None => self.row + 1,
                            };
                            self.row = number;
                            if tag.empty() {
                                continue;
                            }
                            line.clear();
                            line.number = u64::from(number);
                            line.line = line.number;
                            line.hidden = tag.yes(b"hidden", false);
                            self.cells(line)?;
                            if !line.slots.is_empty() || !line.formulas.is_empty() {
                                return Ok(true);
                            }
                        }
                        b"mergeCell" if self.ahead => {}
                        b"mergeCell" | b"col" => self.beside()?,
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
        let row = self.row;
        loop {
            if self.scan.bare()
                && let Some((head, len)) = Head::usual(self.scan.rest(), row)
            {
                self.scan.pass(len);
                next = head.column + 1;
                if !head.empty {
                    self.cell(line, head, false)?;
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
                                        head.column = column(value, row)
                                            .ok_or_else(|| self.scan.misnamed("cell", value))?;
                                    }
                                    b"t" => head.kind = Holds::of(value),
                                    b"s" => head.style = digits(value).unwrap_or(0),
                                    _ => {}
                                }
                            }
                            next = head.column + 1;
                            if !head.empty {
                                self.cell(line, head, true)?;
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

    /// Reads tag by tag what is in a cell. Gives what it holds: a text of its own may stand there though its type says otherwise.
    fn parts(&mut self, line: &mut Line, column: usize, kind: Holds) -> Result<Holds, Error> {
        let mut kind = kind;
        // A text of its own, beside or instead of the value.
        let mut own: Option<String> = None;
        let mut valued = false;
        let mut inside = false;
        let mut wanted = Wanted::Nothing;
        let mut formula = None;
        loop {
            match self.scan.next()? {
                Token::Tag => {
                    let tag = self.scan.tag();
                    let opens = !tag.closes() && !tag.empty();
                    match (tag.local(), tag.closes()) {
                        (b"is", closes) => {
                            inside = opens;
                            if !closes {
                                own = Some(String::new());
                            }
                        }
                        // The last one counts.
                        (b"v", false) => {
                            self.value.clear();
                            valued = true;
                            if opens {
                                wanted = Wanted::Value;
                            }
                        }
                        (b"t", false) if inside && opens => wanted = Wanted::Own,
                        (b"f", false) if self.formulas => {
                            let shared = tag.get(b"t") == Some(b"shared");
                            let shared = shared.then(|| tag.number(b"si")).flatten();
                            formula = Some((shared, String::new()));
                            if opens {
                                wanted = Wanted::Formula;
                            }
                        }
                        (b"v" | b"t" | b"f", true) => wanted = Wanted::Nothing,
                        (b"rPh", false) => self.scan.skip()?,
                        (b"c", true) => break,
                        _ => {}
                    }
                }
                token @ (Token::Text | Token::Raw) if wanted != Wanted::Nothing => {
                    let to = match (&mut formula, &mut own, wanted) {
                        (Some((_, text)), _, Wanted::Formula) | (_, Some(text), Wanted::Own) => {
                            text
                        }
                        _ => &mut self.value,
                    };
                    let bytes = self.scan.bytes();
                    let fits = if token == Token::Raw {
                        std::str::from_utf8(bytes).map(|t| to.push_str(t)).is_ok()
                    } else {
                        xml::unescape(bytes, to)
                    };
                    if !fits {
                        return Err(self.scan.stream.damaged());
                    }
                }
                Token::Text | Token::Raw => {}
                Token::End => return Err(self.scan.stream.damaged()),
            }
        }
        // The type says which of the two is meant; if only one is there it is that.
        if let Some(own) = own.filter(|_| kind == Holds::Inline || !valued) {
            self.value = own;
            kind = Holds::Inline;
        }
        if let Some((shared, text)) = formula {
            self.formula(line, column, shared, text)?;
        }
        Ok(kind)
    }

    /// Reads what is in a cell whose tag was read: `counted` if as a tag, not by its bytes.
    fn cell(&mut self, line: &mut Line, head: Head, counted: bool) -> Result<(), Error> {
        let Head {
            column,
            mut kind,
            style,
            empty: _,
        } = head;
        self.value.clear();
        // As nearly every program writes it; anything else is read tag by tag.
        let plain = match kind {
            Holds::Inline => self.scan.between(b"<is><t>", b"</t></is></c>"),
            Holds::Number
            | Holds::Shared
            | Holds::Text
            | Holds::Bool
            | Holds::Error
            | Holds::Date => self.scan.between(b"<v>", b"</v></c>"),
        };
        if plain {
            if !xml::unescape(self.scan.bytes(), &mut self.value) {
                return Err(self.scan.stream.damaged());
            }
            if counted {
                self.scan.count(false);
            }
        } else {
            if !counted {
                self.scan.count(true);
            }
            kind = self.parts(line, column, kind)?;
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
                .filter(|n| (*n as usize) < self.common.shared.texts.ends.len())
                .map(Slot::Shared)
                .ok_or_else(|| self.scan.stream.damaged())?,
            Holds::Text | Holds::Inline => {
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
                let shows = self.common.shared.shows(style);
                let day = (shows != Shows::Number)
                    .then(|| self.value.trim().parse().ok())
                    .flatten()
                    .and_then(|value| date::when(value, shows, self.common.shared.from_1904));
                match day {
                    Some(when) => slot_of(when),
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

    /// Keeps the formula of a cell; one that others share is moved as if it had been copied.
    fn formula(
        &mut self,
        line: &mut Line,
        column: usize,
        shared: Option<u32>,
        text: String,
    ) -> Result<(), Error> {
        let from = line.text.len();
        if text.is_empty() {
            let master = shared.and_then(|n| self.masters.get(&n));
            let Some((row, first, bits)) = master else {
                return Ok(());
            };
            let down = i64::from(self.row) - i64::from(*row);
            for bit in formula::shared(bits, down, column as i64 - *first as i64) {
                match bit {
                    Bit::Text(text) => line.text.push_str(&text),
                    Bit::Area(area) => area.write(&mut line.text),
                    Bit::Columns(whole) => line.text.push_str(&whole.written()),
                }
            }
        } else {
            line.text.push_str(&text);
            if let Some(n) = shared {
                let bits = formula::parse(&text, &|_| Some(0));
                self.masters.insert(n, (self.row, column, bits));
            }
        }
        let left = self.left.checked_sub((line.text.len() - from) as u64);
        self.left = left.ok_or(Error::TooLarge(Limit::Unpacked))?;
        if line.text.len() > u32::MAX as usize / 2 {
            return Err(Error::TooLarge(Limit::Cell));
        }
        let (a, b) = line.since(from);
        line.formulas.push((column as u32, a, b));
        Ok(())
    }

    /// A day written out, which few programs do; text where it is none.
    fn iso(&self, line: &mut Line, from: usize) -> Slot {
        iso(&self.value, line, from)
    }
}

/// What stands in the parts of a cell.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Wanted {
    Nothing,
    Value,
    Own,
    Formula,
}

/// A day written out; text where it is none.
pub(super) fn iso(value: &str, line: &mut Line, from: usize) -> Slot {
    let text = value.trim().trim_end_matches('Z');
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
    line.text.push_str(value);
    let (a, b) = line.since(from);
    Slot::Text(a, b)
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
    /// written otherwise, or not all there yet, or of another row.
    fn usual(bytes: &[u8], row: u32) -> Option<(Self, usize)> {
        let rest = bytes.strip_prefix(b"<c r=\"")?;
        let (column, mut rest) = letters(rest)?;
        // Ten digits at most, more than any row has.
        let (mut number, mut most) = (0_u64, 10);
        while let [b @ b'0'..=b'9', more @ ..] = rest
            && most > 0
        {
            number = number * 10 + u64::from(b - b'0');
            most -= 1;
            rest = more;
        }
        let [b'"', more @ ..] = rest else {
            return None;
        };
        if number != u64::from(row) {
            return None;
        }
        rest = more;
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
    /// As a formula gives it.
    Text,
    /// One of its own, not in `v` as all others are.
    Inline,
    Bool,
    Error,
    Date,
}

impl Holds {
    fn of(kind: &[u8]) -> Self {
        match kind {
            b"s" => Self::Shared,
            b"str" => Self::Text,
            b"inlineStr" => Self::Inline,
            b"b" => Self::Bool,
            b"e" => Self::Error,
            b"d" => Self::Date,
            _ => Self::Number,
        }
    }
}

/// The column a cell of a row is in, from 0, by its name: `B3`, or as one program writes it, `2_3`. None where that is no cell of this row:
/// it could be meant for any place.
pub(crate) fn column(name: &[u8], row: u32) -> Option<usize> {
    let (column, rest) = match letters(name) {
        Some((column, rest)) => (column, rest),
        None => {
            let at = name.iter().position(|b| *b == b'_')?;
            let column = digits(name.get(..at)?).filter(|n| (1..=16_384).contains(n))?;
            (column as usize - 1, name.get(at + 1..)?)
        }
    };
    (digits(rest) == Some(row)).then_some(column)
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
pub(super) fn characters(text: &mut String, from: usize) {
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
