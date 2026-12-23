use std::io::Write;

use encoding_rs::{Encoder, EncoderResult, Encoding, UTF_8, UTF_16BE, UTF_16LE};
use jiff::civil::Time;

use super::{Column, CsvOptions, Value};
use crate::error::{Error, Wrong};
use crate::number;

const FULL: usize = 32 << 10;

pub(crate) struct Lines<W> {
    out: W,
    options: CsvOptions,
    encoder: Option<Encoder>,
    text: Vec<u8>,
    raw: Vec<u8>,
    columns: Option<usize>,
    row: u64,
}

impl<W: Write> Lines<W> {
    pub fn new(mut out: W, options: &CsvOptions) -> Result<Self, Error> {
        if !between(options.delimiter) {
            return Err(Error::BadOption("delimiter"));
        }
        if !matches!(options.decimal, b'.' | b',') {
            return Err(Error::BadOption("decimal"));
        }
        let encoding = Encoding::for_label(options.encoding.as_bytes())
            // Those cannot be written by the Encoding Standard.
            .filter(|e| *e != UTF_16LE && *e != UTF_16BE)
            .ok_or_else(|| Error::UnknownEncoding(options.encoding.clone()))?;
        if encoding == UTF_8 && options.mark {
            out.write_all(b"\xEF\xBB\xBF")?;
        }
        Ok(Self {
            out,
            options: options.clone(),
            encoder: (encoding != UTF_8).then(|| encoding.new_encoder()),
            text: Vec::with_capacity(FULL * 2),
            raw: Vec::new(),
            columns: None,
            row: 0,
        })
    }

    pub fn sheet(&mut self, columns: Vec<Column>) -> Result<(), Error> {
        if self.columns.is_some() {
            return Err(Error::NoSheet);
        }
        self.columns = Some(columns.len());
        self.row(columns.iter().map(|c| Value::Text(&c.name)))
            .inspect_err(|_| self.columns = None)
    }

    pub fn next_row(&self) -> u64 {
        self.columns.map_or(0, |_| self.row + 1)
    }

    pub fn row<'v>(&mut self, values: impl Iterator<Item = Value<'v>>) -> Result<(), Error> {
        let most = self.columns.ok_or(Error::NoSheet)?;
        let from = self.text.len();
        let mut column = 0;
        let row = self.row + 1;
        for value in values {
            let done = if column < most {
                self.value(value, column)
            } else {
                Err(Wrong::Columns)
            };
            if let Err(wrong) = done {
                self.text.truncate(from);
                return Err(Error::BadValue { row, column, wrong });
            }
            column += 1;
        }
        // Every row has all columns; one that is empty in the only column would be no row.
        for n in column.max(1)..most {
            debug_assert!(n > 0);
            self.text.push(self.options.delimiter);
        }
        if most == 1 && self.text.len() == from {
            self.text.extend_from_slice(b"\"\"");
        }
        self.text.extend_from_slice(b"\r\n");
        self.row = row;
        if self.encoder.is_some() || self.text.len() > FULL {
            self.flush(row)?;
        }
        Ok(())
    }

    fn value(&mut self, value: Value<'_>, column: usize) -> Result<(), Wrong> {
        if column > 0 {
            self.text.push(self.options.delimiter);
        }
        let from = self.text.len();
        let value = value.bare();
        // Writing into a Vec never fails.
        match value {
            Value::Empty
            | Value::Picture(_)
            | Value::Formula(..)
            | Value::Styled(..)
            | Value::Noted(..)
            | Value::Over(..) => {}
            Value::Text(s) | Value::Link(s, _) => self.words(s, self.options.guard),
            Value::Number(s) => {
                if !number::is_decimal(s) {
                    return Err(Wrong::Number);
                }
                self.text.extend_from_slice(s.as_bytes());
                self.point(from);
            }
            Value::Int(n) => number::int(n, &mut self.text),
            Value::Money(amount, currency) => {
                let decimals = number::decimals(currency).ok_or(Wrong::Currency)?;
                number::scaled(amount, decimals, &mut self.text);
                self.point(from);
            }
            Value::Bool(yes) => {
                let word: &[u8] = if yes { b"true" } else { b"false" };
                self.text.extend_from_slice(word);
            }
            Value::Date(day) => {
                let _ = write!(self.text, "{day}");
            }
            Value::DateTime(at) => {
                let _ = write!(self.text, "{} ", at.date());
                self.clock(at.time());
            }
            Value::Time(at) => self.clock(at),
            Value::Duration(long) => {
                let seconds = long.as_secs().unsigned_abs();
                let minus = if long.is_negative() { "-" } else { "" };
                let (hours, minutes) = (seconds / 3600, seconds / 60 % 60);
                let _ = write!(self.text, "{minus}{hours}:{minutes:02}:{:02}", seconds % 60);
            }
        }
        let words = matches!(value, Value::Text(_) | Value::Link(..));
        if self.options.quote_all && !words {
            self.text.insert(from, b'"');
            self.text.push(b'"');
        }
        Ok(())
    }

    /// Writes the point of a number as it was asked for; in quotes, if it is what stands between the columns.
    fn point(&mut self, from: usize) {
        let decimal = self.options.decimal;
        if decimal == b'.' {
            return;
        }
        let number = self.text.get_mut(from..).unwrap_or_default();
        if let Some(point) = number.iter_mut().find(|b| **b == b'.') {
            *point = decimal;
            if decimal == self.options.delimiter && !self.options.quote_all {
                self.text.insert(from, b'"');
                self.text.push(b'"');
            }
        }
    }

    fn clock(&mut self, at: Time) {
        let _ = write!(
            self.text,
            "{:02}:{:02}:{:02}",
            at.hour(),
            at.minute(),
            at.second()
        );
        if at.millisecond() > 0 {
            let _ = write!(self.text, ".{:03}", at.millisecond());
        }
    }

    fn words(&mut self, text: &str, guard: bool) {
        let bytes = text.as_bytes();
        // Spreadsheets drop control characters, and see what is behind them.
        let begins = |c: char| {
            c.is_control() || matches!(c, '=' | '+' | '-' | '@' | '＝' | '＋' | '－' | '＠')
        };
        // Nearly all texts begin with a letter or a digit.
        let first = bytes.first().copied().unwrap_or(b'a');
        let guard = guard && !first.is_ascii_alphanumeric() && text.starts_with(begins);
        let between = self.options.delimiter;
        let space = |b: Option<&u8>| b.is_some_and(u8::is_ascii_whitespace);
        // All of it is looked at without stopping, many bytes at once.
        let odd = bytes.iter().fold(false, |odd, b| {
            odd | (*b == b'"')
                | (*b == b'\n')
                | (*b == b'\r')
                | (*b == between)
                | (*b == b',')
                | (*b == b';')
                | (*b == b'\t')
        });
        let quote = self.options.quote_all
            || space(bytes.first())
            || space(bytes.last())
            || (odd && self.has_to_be_quoted(bytes));
        if quote {
            self.text.push(b'"');
        }
        if guard {
            self.text.push(b'\'');
        }
        if quote && bytes.contains(&b'"') {
            for b in bytes {
                if *b == b'"' {
                    self.text.push(b'"');
                }
                self.text.push(*b);
            }
        } else {
            self.text.extend_from_slice(bytes);
        }
        if quote {
            self.text.push(b'"');
        }
    }

    fn has_to_be_quoted(&self, bytes: &[u8]) -> bool {
        let mut before = 0;
        bytes.iter().any(|b| {
            // Where the file is taken apart at something else, no new cell may begin with a formula.
            let apart = self.options.guard && matches!(before, b',' | b';' | b'\t');
            let formula = apart && matches!(b, b'=' | b'+' | b'-' | b'@' | 0..0x20);
            before = *b;
            formula || matches!(b, b'"' | b'\n' | b'\r') || *b == self.options.delimiter
        })
    }

    /// Gives what is written to `out`. In another encoding that is row by row, to tell which has a character it lacks.
    fn flush(&mut self, row: u64) -> Result<(), Error> {
        let Some(encoder) = &mut self.encoder else {
            self.out.write_all(&self.text)?;
            self.text.clear();
            return Ok(());
        };
        let text = std::str::from_utf8(&self.text).unwrap_or_default();
        let need = encoder.max_buffer_length_from_utf8_without_replacement(text.len());
        self.raw.clear();
        self.raw.reserve(need.unwrap_or(text.len() * 4));
        let (result, used) =
            encoder.encode_from_utf8_to_vec_without_replacement(text, &mut self.raw, false);
        if let EncoderResult::Unmappable(_) = result {
            let before = self.text.get(..used).unwrap_or_default();
            let column = columns(before, self.options.delimiter);
            self.text.clear();
            self.row = row - 1;
            let wrong = Wrong::Character;
            return Err(Error::BadValue { row, column, wrong });
        }
        self.out.write_all(&self.raw)?;
        self.text.clear();
        Ok(())
    }

    pub fn finish(mut self) -> Result<W, Error> {
        if self.columns.is_none() {
            return Err(Error::NoSheet);
        }
        if self.encoder.is_none() {
            self.flush(self.row)?;
        }
        self.out.flush()?;
        Ok(self.out)
    }
}

/// Whether a character can stand between the columns of a CSV file: not one that a cell or its quotes are made of.
pub(crate) fn between(c: u8) -> bool {
    c.is_ascii()
        && !c.is_ascii_alphanumeric()
        && !matches!(c, 0 | b'"' | b'\r' | b'\n' | b'-' | b'+' | b'.')
}

/// The column that is being written behind this much of a row.
fn columns(row: &[u8], delimiter: u8) -> usize {
    let mut inside = false;
    row.iter()
        .filter(|b| {
            inside ^= **b == b'"';
            !inside && **b == delimiter
        })
        .count()
}
