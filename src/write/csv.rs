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
        // Writing into a Vec never fails.
        match value.bare() {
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
                self.words(s, false);
            }
            Value::Int(n) => {
                let _ = write!(self.text, "{n}");
            }
            Value::Money(amount, currency) => {
                let decimals = number::decimals(currency).ok_or(Wrong::Currency)?;
                number::scaled(amount, decimals, &mut self.text);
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
        Ok(())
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
        let guard = guard
            && matches!(
                bytes.first(),
                Some(b'=' | b'+' | b'-' | b'@' | b'\t' | b'\r')
            );
        let space = |b: Option<&u8>| b.is_some_and(u8::is_ascii_whitespace);
        let quote = space(bytes.first())
            || space(bytes.last())
            || bytes
                .iter()
                .any(|b| matches!(b, b'"' | b'\n' | b'\r') || *b == self.options.delimiter);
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
