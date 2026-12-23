//! Text files with something between their columns.

use std::io::{Read, Seek, SeekFrom};

use encoding_rs::{Decoder, DecoderResult, Encoding};

use super::{Csv, Line, ReadOptions, Sheet, Slot, Source, detect};
use crate::error::{Error, Limit};
use crate::write::csv::between;

const CHUNK: usize = 32 << 10;

#[derive(Debug)]
pub(crate) struct Lines<R> {
    file: R,
    encoding: &'static Encoding,
    /// Where the text begins, behind the mark of its encoding.
    start: u64,
    decoder: Decoder,
    raw: Vec<u8>,
    ended: bool,
    /// Text not read yet begins at `at`.
    text: String,
    at: usize,
    delimiter: u8,
    quote: u8,
    escape: u8,
    lossy: bool,
    /// The row read last, and the line of the file that comes next.
    number: u64,
    line: u64,
    /// The last row ended with a carriage return: a line feed behind it belongs to it.
    returned: bool,
    pub(super) sheets: Vec<Sheet>,
    most_columns: usize,
    most_cell: usize,
    most_bytes: u64,
    left: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Start,
    Plain,
    Quoted,
    Escaped,
    Closed,
}

impl<R: Read + Seek> Lines<R> {
    pub fn open(mut file: R, options: &ReadOptions) -> Result<Self, Error> {
        let Csv {
            encoding,
            delimiter,
            quote,
            escape,
            country,
            lossy,
        } = &options.csv;
        if !matches!(options.sheet, super::Pick::First | super::Pick::At(0)) {
            return Err(Error::NoSheet);
        }
        file.seek(SeekFrom::Start(0))?;
        let (encoding, start) =
            detect::encoding(&mut file, encoding.as_deref(), country.as_deref())?;
        let quote = quote.unwrap_or(b'"');
        let escape = escape.unwrap_or(quote);
        for (is, what) in [
            (
                delimiter.is_none_or(|d| between(d) && d != quote),
                "delimiter",
            ),
            (quote.is_ascii_punctuation(), "quote"),
            (escape.is_ascii_punctuation(), "escape"),
        ] {
            if !is {
                return Err(Error::BadOption(what));
            }
        }
        let limits = &options.limits;
        let mut lines = Self {
            file,
            encoding,
            start,
            decoder: encoding.new_decoder_without_bom_handling(),
            raw: vec![0; CHUNK],
            ended: false,
            text: String::new(),
            at: 0,
            delimiter: delimiter.unwrap_or(0),
            quote,
            escape,
            lossy: *lossy,
            number: 0,
            line: 1,
            returned: false,
            sheets: vec![Sheet {
                name: String::new(),
                hidden: false,
            }],
            most_columns: limits.columns,
            most_cell: limits.cell.max(1 << 16),
            most_bytes: limits.unpacked,
            left: limits.unpacked,
        };
        lines.again()?;
        if lines.delimiter == 0 {
            lines.delimiter = detect::delimiter(lines.rest(), quote, lines.ended);
        }
        Ok(lines)
    }

    pub fn again(&mut self) -> Result<(), Error> {
        self.file.seek(SeekFrom::Start(self.start))?;
        self.decoder = self.encoding.new_decoder_without_bom_handling();
        self.text.clear();
        self.ended = false;
        self.at = 0;
        self.number = 0;
        self.line = 1;
        self.returned = false;
        self.left = self.most_bytes;
        while !self.ended && self.text.len() < CHUNK / 2 {
            self.more()?;
        }
        // Excel lets the first line say what stands between the columns: `sep=;`. It is no row.
        let mut said = self.text.bytes().skip(4);
        if self.text.starts_with("sep=")
            && let Some(said_between) = said.next().filter(|b| between(*b))
            && matches!(said.next(), Some(b'\r' | b'\n') | None)
        {
            self.delimiter = said_between;
            self.at = 5;
            self.returned = self.text.as_bytes().get(5) == Some(&b'\r');
            self.at += usize::from(self.text.len() > 5);
            self.line = 2;
        }
        Ok(())
    }

    pub fn source(&self) -> Source {
        Source::Csv {
            encoding: self.encoding.name(),
            delimiter: self.delimiter,
        }
    }

    pub fn into_file(self) -> R {
        self.file
    }

    fn rest(&self) -> &str {
        self.text.get(self.at..).unwrap_or_default()
    }

    /// Gets more text behind what is not read yet; nothing more once `ended`.
    fn more(&mut self) -> Result<(), Error> {
        self.text.drain(..self.at);
        self.at = 0;
        let got = self.file.read(&mut self.raw)?;
        self.ended = got == 0;
        self.left = self
            .left
            .checked_sub(got as u64)
            .ok_or(Error::TooLarge(Limit::Unpacked))?;
        let mut raw = self.raw.get(..got).unwrap_or_default();
        let need = self.decoder.max_utf8_buffer_length_without_replacement(got);
        self.text.reserve(need.unwrap_or(got * 3) + 8);
        loop {
            let (result, used) =
                self.decoder
                    .decode_to_string_without_replacement(raw, &mut self.text, self.ended);
            raw = raw.get(used..).unwrap_or_default();
            match result {
                DecoderResult::InputEmpty => return Ok(()),
                DecoderResult::OutputFull => self.text.reserve(raw.len() * 3 + 8),
                DecoderResult::Malformed(_, _) if self.lossy => {
                    self.text.push('\u{FFFD}');
                }
                DecoderResult::Malformed(_, _) => {
                    let line = self.line + feeds(&self.text);
                    return Err(Error::BadText { line });
                }
            }
        }
    }

    /// Reads a row; one without anything in it as well. False at the end of the file.
    pub fn next(&mut self, line: &mut Line) -> Result<bool, Error> {
        line.clear();
        let mut state = State::Start;
        let mut from = 0;
        let mut column = 0;
        let mut opened = 0;
        let mut begun = false;
        loop {
            // Not through `rest`: the text and the line are used at once.
            let rest = self.text.get(self.at..).unwrap_or_default();
            let bytes = rest.as_bytes();
            let Some(first) = bytes.first().copied() else {
                if !self.ended {
                    self.more()?;
                    continue;
                }
                match state {
                    State::Quoted | State::Escaped => {
                        return Err(Error::OpenQuote { line: opened });
                    }
                    State::Start | State::Plain | State::Closed => {}
                }
                if begun {
                    self.close(line, from, column)?;
                }
                return Ok(begun);
            };
            if !begun {
                if std::mem::take(&mut self.returned) && first == b'\n' {
                    self.at += 1;
                    continue;
                }
                begun = true;
                self.number += 1;
                line.number = self.number;
                line.line = self.line;
            }
            match state {
                State::Start => {
                    state = if first == self.quote {
                        opened = self.line;
                        self.at += 1;
                        State::Quoted
                    } else {
                        State::Plain
                    };
                }
                State::Plain => {
                    let end = memchr::memchr3(self.delimiter, b'\n', b'\r', bytes);
                    let text = rest.get(..end.unwrap_or(rest.len())).unwrap_or_default();
                    line.text.push_str(text);
                    self.at += text.len();
                    let Some(end) = end.and_then(|e| bytes.get(e)) else {
                        self.fits(line, from)?;
                        continue;
                    };
                    self.at += 1;
                    self.close(line, from, column)?;
                    if *end != self.delimiter {
                        self.line += 1;
                        self.returned = *end == b'\r';
                        return Ok(true);
                    }
                    from = line.text.len();
                    column += 1;
                    state = State::Start;
                }
                State::Quoted => {
                    let end = memchr::memchr2(self.quote, self.escape, bytes);
                    let text = rest.get(..end.unwrap_or(rest.len())).unwrap_or_default();
                    line.text.push_str(text);
                    self.line += feeds(text);
                    self.at += text.len();
                    if let Some(end) = end.and_then(|e| bytes.get(e)) {
                        self.at += 1;
                        state = if *end == self.quote {
                            State::Closed
                        } else {
                            State::Escaped
                        };
                    }
                    self.fits(line, from)?;
                }
                State::Escaped => {
                    if let Some(c) = rest.chars().next() {
                        line.text.push(c);
                        self.line += u64::from(c == '\n');
                        self.at += c.len_utf8();
                    }
                    state = State::Quoted;
                }
                State::Closed => {
                    if first == self.quote {
                        line.text.push(char::from(first));
                        self.at += 1;
                        state = State::Quoted;
                    } else {
                        // Whatever stands between a closing quote and the next column belongs to the cell.
                        state = State::Plain;
                    }
                }
            }
        }
    }

    fn fits(&self, line: &Line, from: usize) -> Result<(), Error> {
        // A row may be long, not endless.
        let all = line.text.len();
        if all - from > self.most_cell || all > self.most_cell.saturating_mul(16) {
            return Err(Error::TooLarge(Limit::Cell));
        }
        Ok(())
    }

    fn close(&self, line: &mut Line, from: usize, column: usize) -> Result<(), Error> {
        self.fits(line, from)?;
        if line.text.len() == from {
            return Ok(());
        }
        if column >= self.most_columns {
            return Err(Error::TooLarge(Limit::Columns));
        }
        let (a, b) = line.since(from);
        line.put(column, Slot::Text(a, b), 0);
        Ok(())
    }
}

fn feeds(text: &str) -> u64 {
    memchr::memchr_iter(b'\n', text.as_bytes()).count() as u64
}
