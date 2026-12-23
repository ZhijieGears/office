//! OpenDocument spreadsheets (ISO/IEC 26300-3 clause 9): all sheets stand in one part.

use std::collections::HashSet;
use std::io::{Read, Seek};

use jiff::SignedDuration;

use super::book::iso;
use super::xlsb::text_slot;
use super::{Common, Line, Merged, Pick, ReadOptions, Sheet, Slot};
use crate::error::{Error, Limit};
use crate::kind::Kind;
use crate::number;
use crate::scan::{Scan, Token};
use crate::xml::Whose;
use crate::xml::{self, Tag};
use crate::zip::Directory;

const CONTENT: &str = "content.xml";
/// More rows and columns no program has.
const ROWS: u64 = 1 << 24;
const COLUMNS: u64 = 16_384;

#[derive(Debug)]
pub(crate) struct Content<R> {
    pub(super) scan: Scan<R>,
    directory: Directory,
    pub(super) common: Common,
    /// The number of the next row, from 0.
    row: u64,
    /// The row in `line` stands so often more.
    again: u64,
    inside: bool,
    formulas: bool,
    ahead: bool,
    most_columns: usize,
    most_merged: usize,
    most_cell: usize,
    /// Cells that may still stand for others: a few letters can say that a row is there a million times.
    left: u64,
    most_left: u64,
}

/// What a cell says it holds.
#[derive(Clone, Copy)]
enum Holds {
    Number,
    Day,
    Time,
    Bool,
    Text,
}

/// What a cell says before its text comes.
struct Said {
    slot: Option<Slot>,
    error: bool,
}

fn times(tag: Tag<'_>, name: &[u8], most: u64) -> u64 {
    let n = tag
        .get(name)
        .and_then(|n| std::str::from_utf8(n).ok()?.parse().ok());
    n.unwrap_or(1).clamp(1, most)
}

impl<R: Read + Seek> Content<R> {
    pub fn open(scan: Scan<R>, directory: Directory, options: &ReadOptions) -> Result<Self, Error> {
        let limits = &options.limits;
        let mut book = Self {
            scan,
            directory,
            common: Common {
                kind: Kind::Ods,
                ..Common::default()
            },
            row: 0,
            again: 0,
            inside: false,
            formulas: options.formulas,
            ahead: options.repeat_merged,
            most_columns: limits.columns,
            most_merged: usize::try_from(limits.rows).unwrap_or(usize::MAX),
            most_cell: limits.cell.max(1 << 16),
            left: 0,
            most_left: limits.rows.saturating_mul(16),
        };
        book.start()?;
        let mut unseen = HashSet::new();
        let mut style = String::new();
        let mut deep = 0;
        loop {
            match book.scan.next()? {
                Token::Tag => {
                    let tag = book.scan.tag();
                    match (tag.local(), tag.closes()) {
                        (b"style", false) => style = tag.text(b"name").unwrap_or_default(),
                        (b"table-properties", false) if !tag.yes(b"display", true) => {
                            unseen.insert(std::mem::take(&mut style));
                        }
                        (b"table", true) => deep -= 1,
                        (b"table", false) if !tag.empty() => {
                            deep += 1;
                            if deep == 1 {
                                let name = tag.text(b"name").unwrap_or_default();
                                let style = tag.text(b"style-name").unwrap_or_default();
                                let hidden = unseen.contains(&style);
                                book.common.sheets.push(Sheet { name, hidden });
                                // Between its rows there is nothing to look for yet.
                                book.scan.behind(b"table>")?;
                            }
                        }
                        _ => {}
                    }
                }
                Token::End => break,
                Token::Text | Token::Raw => {}
            }
        }
        book.go(&options.sheet)?;
        Ok(book)
    }

    fn start(&mut self) -> Result<(), Error> {
        let entry = self.directory.find(CONTENT);
        self.scan
            .open(entry.ok_or_else(|| Error::damaged(CONTENT))?, Whose::All)
    }

    pub fn go(&mut self, pick: &Pick) -> Result<(), Error> {
        let at = self.common.find(pick)?;
        self.common.open(at);
        self.enter(at)?;
        if std::mem::take(&mut self.ahead) {
            let mut line = Line::default();
            while self.next(&mut line)? {
                self.again = 0;
            }
            self.enter(at)?;
            self.ahead = true;
        }
        Ok(())
    }

    /// Goes to the first row of a sheet.
    fn enter(&mut self, sheet: usize) -> Result<(), Error> {
        self.start()?;
        (self.row, self.again, self.inside) = (0, 0, true);
        self.left = self.most_left;
        let mut left = sheet + 1;
        let mut deep = 0;
        while left > 0 {
            match self.scan.next()? {
                Token::Tag => {
                    let tag = self.scan.tag();
                    match (tag.local(), tag.closes()) {
                        (b"table", true) => deep -= 1,
                        (b"table", false) if !tag.empty() => {
                            deep += 1;
                            left -= usize::from(deep == 1);
                            if left > 0 {
                                self.scan.behind(b"table>")?;
                            }
                        }
                        _ => {}
                    }
                }
                Token::End => return Err(self.scan.stream.damaged()),
                Token::Text | Token::Raw => {}
            }
        }
        Ok(())
    }

    fn repeat(&mut self, cells: u64) -> Result<(), Error> {
        let left = self.left.checked_sub(cells);
        self.left = left.ok_or(Error::TooLarge(Limit::Repeats))?;
        Ok(())
    }

    pub fn next(&mut self, line: &mut Line) -> Result<bool, Error> {
        if self.again > 0 {
            self.again -= 1;
            self.repeat(line.slots.len() as u64)?;
            self.row += 1;
            line.number += 1;
            line.line = line.number;
            return Ok(true);
        }
        line.clear();
        let mut columns = 0;
        while self.inside {
            match self.scan.next()? {
                Token::Tag => {
                    let tag = self.scan.tag();
                    match (tag.local(), tag.closes()) {
                        (b"table", true) => self.inside = false,
                        // Pictures and buttons that lie on the sheet, and notes on how to print it.
                        (b"shapes" | b"forms" | b"named-expressions", false) => self.scan.skip()?,
                        (b"table-column", false) => {
                            let n = times(tag, b"number-columns-repeated", COLUMNS) as u32;
                            if tag.get(b"visibility").is_some_and(|v| v != b"visible")
                                && !self.ahead
                            {
                                self.common.hide(columns, columns + n - 1);
                            }
                            columns = columns.saturating_add(n);
                        }
                        (b"table-row", false) => {
                            let n = times(tag, b"number-rows-repeated", ROWS);
                            let hidden = tag.get(b"visibility").is_some_and(|v| v != b"visible");
                            let empty = tag.empty();
                            if !empty {
                                self.cells(line)?;
                            }
                            self.row += n;
                            if self.row > ROWS {
                                return Err(Error::TooLarge(Limit::Rows));
                            }
                            if line.slots.is_empty() && line.formulas.is_empty() {
                                continue;
                            }
                            line.number = self.row - n + 1;
                            line.line = line.number;
                            line.hidden = hidden;
                            self.again = n - 1;
                            self.row -= n - 1;
                            return Ok(true);
                        }
                        _ => {}
                    }
                }
                Token::End => return Err(self.scan.stream.damaged()),
                Token::Text | Token::Raw => {}
            }
        }
        Ok(false)
    }

    fn cells(&mut self, line: &mut Line) -> Result<(), Error> {
        let mut next = 0_u64;
        loop {
            match self.scan.next()? {
                Token::Tag => {
                    let tag = self.scan.tag();
                    match (tag.local(), tag.closes()) {
                        (b"table-row", true) => return Ok(()),
                        (b"table-cell" | b"covered-table-cell", false) => {
                            let times = times(tag, b"number-columns-repeated", COLUMNS);
                            let column = next as usize;
                            next += times;
                            if next > COLUMNS * 2 {
                                return Err(Error::TooLarge(Limit::Columns));
                            }
                            self.cell(line, column, times)?;
                        }
                        _ => {}
                    }
                }
                Token::End => return Err(self.scan.stream.damaged()),
                Token::Text | Token::Raw => {}
            }
        }
    }

    fn cell(&mut self, line: &mut Line, column: usize, times: u64) -> Result<(), Error> {
        let tag = self.scan.tag();
        let empty = tag.empty();
        let (mut kind, mut value, mut formula) = (&b""[..], None, None);
        let (mut error, mut wide, mut high) = (false, 1, 1);
        for (name, said) in tag.attributes() {
            match xml::local(name) {
                // LibreOffice says what is an error in an attribute of its own.
                b"value-type" if said == b"error" => error = true,
                b"value-type" => kind = said,
                b"value" | b"date-value" | b"time-value" | b"boolean-value" | b"string-value" => {
                    value = Some(said);
                }
                b"formula" => formula = Some(said),
                b"number-columns-spanned" => wide = xml::digits(said).unwrap_or(1),
                b"number-rows-spanned" => high = xml::digits(said).unwrap_or(1),
                _ => {}
            }
        }
        let text = |said: &[u8]| {
            let mut out = String::new();
            xml::unescape(said, &mut out).then_some(out)
        };
        let formula = formula.filter(|_| self.formulas).and_then(text);
        // Which error it is, only the text shows.
        let value = value.filter(|_| !error).and_then(text);
        let kind = match kind {
            b"float" | b"percentage" | b"currency" => Holds::Number,
            b"date" => Holds::Day,
            b"time" => Holds::Time,
            b"boolean" => Holds::Bool,
            _ => Holds::Text,
        };
        if (wide > 1 || high > 1) && !tag.local().starts_with(b"covered") {
            let (row, column) = (self.row as u32 + 1, column as u32);
            // Known already, where merged cells were looked for before the rows.
            let known = self
                .common
                .merged
                .binary_search_by_key(&(row, column), |m| (m.rows.0, m.columns.0));
            if known.is_err() {
                self.common.merged.push(Merged {
                    rows: (row, row.saturating_add(high - 1)),
                    columns: (column, column.saturating_add(wide - 1)),
                });
            }
            if self.common.merged.len() > self.most_merged {
                return Err(Error::TooLarge(Limit::Rows));
            }
        }
        let from = line.text.len();
        let slot = match (kind, value) {
            (Holds::Number, Some(value)) => {
                if !number::plain(&value, &mut line.text) {
                    return Err(self.scan.stream.damaged());
                }
                let (a, b) = line.since(from);
                Some(Slot::Number(a, b))
            }
            (Holds::Day, Some(value)) => Some(iso(&value, line, from)),
            (Holds::Time, Some(value)) => Some(clock(&value, line)),
            (Holds::Bool, Some(value)) => Some(Slot::Bool(value == "true")),
            (Holds::Text, Some(value)) => Some(text_slot(line, &value, error)),
            (_, None) => None,
        };
        let slot = if empty {
            slot
        } else {
            let said = Said { slot, error };
            self.words(line, said)?
        };
        if let Some(formula) = formula {
            // of:=SUM([.A1:.A3]) as others write it: SUM(A1:A3).
            let from = line.text.len();
            line.text.push_str(&plain(&formula));
            let (a, b) = line.since(from);
            line.formulas.push((column as u32, a, b));
        }
        let Some(slot) = slot.filter(|s| !matches!(s, Slot::Empty)) else {
            return Ok(());
        };
        if column + times as usize > self.most_columns {
            return Err(Error::TooLarge(Limit::Columns));
        }
        self.repeat(times - 1)?;
        for n in 0..times as usize {
            line.put(column + n, slot, 0);
        }
        Ok(())
    }

    /// Reads to the end of a cell; its paragraphs are the value of one that has no other.
    fn words(&mut self, line: &mut Line, said: Said) -> Result<Option<Slot>, Error> {
        let mut text = String::new();
        let mut paragraphs = 0;
        let mut inside = 0;
        loop {
            if text.len() > self.most_cell {
                return Err(Error::TooLarge(Limit::Cell));
            }
            match self.scan.next()? {
                Token::Tag => {
                    let tag = self.scan.tag();
                    match (tag.local(), tag.closes()) {
                        (b"table-cell" | b"covered-table-cell", true) => break,
                        // What people wrote beside it, and a picture in it.
                        (b"annotation" | b"frame", false) if inside == 0 => self.scan.skip()?,
                        (b"p", false) => {
                            if paragraphs > 0 {
                                text.push('\n');
                            }
                            paragraphs += 1;
                            inside += i32::from(!tag.empty());
                        }
                        (b"p", true) => inside -= 1,
                        (b"s", false) if inside > 0 => {
                            let n = times(tag, b"c", 1000) as usize;
                            text.extend(std::iter::repeat_n(' ', n));
                        }
                        (b"tab", false) if inside > 0 => text.push('\t'),
                        (b"line-break", false) if inside > 0 => text.push('\n'),
                        _ => {}
                    }
                }
                Token::Text if inside > 0 && said.slot.is_none() => {
                    let mut piece = String::new();
                    if !xml::unescape(self.scan.bytes(), &mut piece) {
                        return Err(self.scan.stream.damaged());
                    }
                    // Line ends in the file are nothing but space.
                    text.push_str(&piece.replace(['\n', '\r', '\t'], " "));
                }
                Token::Raw if inside > 0 => {
                    text.push_str(&String::from_utf8_lossy(self.scan.bytes()));
                }
                Token::Text | Token::Raw => {}
                Token::End => return Err(self.scan.stream.damaged()),
            }
        }
        Ok(said
            .slot
            .or_else(|| Some(text_slot(line, &text, said.error))))
    }
}

/// A time or hours, `PT08H30M00S`: below a day it is a time.
fn clock(value: &str, line: &mut Line) -> Slot {
    match value.parse::<SignedDuration>() {
        Ok(long) => {
            let day = SignedDuration::from_hours(24);
            if !long.is_negative() && long < day {
                let time = jiff::civil::Time::midnight().checked_add(long);
                time.map_or(Slot::Duration(long), Slot::Time)
            } else {
                Slot::Duration(long)
            }
        }
        Err(_) => text_slot(line, value, false),
    }
}

/// A formula of OpenFormula with the places as Excel writes them.
fn plain(formula: &str) -> String {
    let formula = formula.split_once(":=").map_or(formula, |(_, f)| f);
    let mut out = String::new();
    let mut quoted = false;
    let mut place = false;
    let mut before = ' ';
    for c in formula.chars() {
        match c {
            '"' => quoted = !quoted,
            '[' if !quoted => {
                place = true;
                before = c;
                continue;
            }
            ']' if place => {
                place = false;
                before = c;
                continue;
            }
            // [.A1] is a place in this sheet, [$Other.A1] one in another.
            '.' if place => {
                if !matches!(before, '[' | ':') {
                    out.push('!');
                }
                before = c;
                continue;
            }
            '$' if place && before == '[' => {
                before = c;
                continue;
            }
            ';' if !quoted => {
                out.push(',');
                continue;
            }
            _ => {}
        }
        before = c;
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formulas_name_places_as_excel_does() {
        for (open, is) in [
            ("of:=SUM([.A1:.B2];1)", "SUM(A1:B2,1)"),
            ("of:=[$Other.A1]*2", "Other!A1*2"),
            ("of:=[.$A$1]&\";[.x]\"", "$A$1&\";[.x]\""),
            ("of:=['My sheet'.A1]", "'My sheet'!A1"),
        ] {
            assert_eq!(plain(open), is);
        }
    }
}
