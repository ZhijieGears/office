//! Tables written row by row.

mod book;
mod csv;

pub(crate) use book::{ROWS, TEXT, characters, letters};

use std::io::Write;

use jiff::SignedDuration;
use jiff::civil::{Date, DateTime, Time};

use crate::error::Error;

/// What to write into a cell.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Value<'a> {
    /// Nothing.
    #[default]
    Empty,
    /// A text: never a formula, whatever it begins with.
    Text(&'a str),
    /// A number as a decimal is written: `-12.50`. In a workbook, one with more than 15 digits that count is written as text, as it would lose the rest.
    Number(&'a str),
    /// A whole number.
    Int(i64),
    /// An amount in the smallest unit of its currency, by three letters: 1250 and `EUR` is 12.50.
    Money(i64, &'a str),
    /// True or false.
    Bool(bool),
    /// A day. Before 1900 a workbook has none: it is written as text.
    Date(Date),
    /// A day and a time by the clock on the wall, to the millisecond.
    DateTime(DateTime),
    /// A time of day, to the millisecond.
    Time(Time),
    /// Hours that go on past 24.
    Duration(SignedDuration),
    /// A text that leads to an address, `http`, `https` or `mailto`. Only the text in a CSV file, for another address, and behind the 65530th of a sheet.
    Link(&'a str, &'a str),
}

impl<'a> From<&'a str> for Value<'a> {
    fn from(s: &'a str) -> Self {
        Self::Text(s)
    }
}

impl<'a, T: Into<Value<'a>>> From<Option<T>> for Value<'a> {
    fn from(value: Option<T>) -> Self {
        value.map_or(Self::Empty, Into::into)
    }
}

/// A column: its name, and how what is in it looks. What it holds is up to each value.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Column {
    pub(crate) name: String,
    pub(crate) decimals: Option<u8>,
    pub(crate) format: Option<String>,
    pub(crate) currency: bool,
    pub(crate) wrap: bool,
    pub(crate) width: Option<f64>,
    pub(crate) choices: Vec<String>,
}

impl Column {
    /// A column of this name.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            ..Self::default()
        }
    }

    /// Shows numbers with so many decimals and with separators between the thousands. Amounts have those of their currency.
    #[must_use]
    pub fn decimals(mut self, decimals: u8) -> Self {
        self.decimals = Some(decimals.min(30));
        self
    }

    /// Shows the currency behind amounts. They stay numbers.
    #[must_use]
    pub fn currency(mut self) -> Self {
        self.currency = true;
        self
    }

    /// Shows numbers and days in a number format of Excel: `0.00%`, `dd/mm/yyyy`. With `@` what people type into the column stays text.
    #[must_use]
    pub fn format(mut self, format: impl Into<String>) -> Self {
        self.format = Some(format.into());
        self
    }

    /// Breaks long texts into lines.
    #[must_use]
    pub fn wrap(mut self) -> Self {
        self.wrap = true;
        self
    }

    /// Makes it so many digits wide; without, as wide as its longest text among the first thousand rows, from 8 to 60.
    #[must_use]
    pub fn width(mut self, digits: f64) -> Self {
        self.width = Some(digits.clamp(0.0, 255.0));
        self
    }

    /// Offers these to who types into the column, and refuses others.
    #[must_use]
    pub fn choices<S: Into<String>>(mut self, choices: impl IntoIterator<Item = S>) -> Self {
        self.choices = choices.into_iter().map(Into::into).collect();
        self
    }
}

/// How a workbook is written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkbookOptions {
    /// How hard it is packed, 1 to 9. Behind 3 it takes twice as long or more for a twentieth less.
    pub level: u32,
    /// Keeps the names of the columns in sight.
    pub freeze: bool,
    /// Lets people filter by each column.
    pub filter: bool,
    /// Who made it, for the properties of the file.
    pub creator: Option<String>,
    /// When, in UTC, for the properties of the file.
    pub created: Option<DateTime>,
}

impl Default for WorkbookOptions {
    fn default() -> Self {
        Self {
            level: 3,
            freeze: true,
            filter: true,
            creator: None,
            created: None,
        }
    }
}

/// How a CSV file is written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CsvOptions {
    /// What stands between the columns; an ASCII character.
    pub delimiter: u8,
    /// A name of the Encoding Standard. UTF-8 has its mark in front, without which Excel takes it for something else.
    pub encoding: String,
    /// Whether UTF-8 has that mark.
    pub mark: bool,
    /// Puts `'` in front of a text that begins with `=`, `+`, `-`, `@`, a tab or a carriage return, which spreadsheets would reckon as a formula.
    pub guard: bool,
}

impl Default for CsvOptions {
    fn default() -> Self {
        Self {
            delimiter: b',',
            encoding: "utf-8".to_owned(),
            mark: true,
            guard: true,
        }
    }
}

#[allow(
    clippy::large_enum_variant,
    reason = "there is one of them for a whole file"
)]
enum Body<W: Write> {
    Book(book::Book<W>),
    Lines(csv::Lines<W>),
}

/// Writes an Excel workbook or a CSV file row by row, from the beginning to the end of `W`, which need not be a file. In memory are at
/// most a megabyte of rows, however many there are.
pub struct Writer<W: Write> {
    body: Box<Body<W>>,
}

impl<W: Write> Writer<W> {
    /// Begins a workbook.
    pub fn workbook(out: W, options: &WorkbookOptions) -> Result<Self, Error> {
        let book = book::Book::new(out, options)?;
        Ok(Self {
            body: Box::new(Body::Book(book)),
        })
    }

    /// Begins a CSV file.
    pub fn csv(out: W, options: &CsvOptions) -> Result<Self, Error> {
        let lines = csv::Lines::new(out, options)?;
        Ok(Self {
            body: Box::new(Body::Lines(lines)),
        })
    }

    /// Begins a sheet with a row of the names of its columns; the one before it is done. A CSV file has only one, whose name is left out.
    ///
    /// A name has 1 to 31 characters, none of them `[ ] : * ? / \`, no `'` at its ends, and is there once whatever the case.
    pub fn sheet(&mut self, name: &str, columns: Vec<Column>) -> Result<(), Error> {
        match self.body.as_mut() {
            Body::Book(book) => book.sheet(name, columns),
            Body::Lines(lines) => lines.sheet(columns),
        }
    }

    /// Writes a row. After an error in one of its values, nothing of it is written, and the next may be.
    pub fn row<'v, V: Into<Value<'v>>>(
        &mut self,
        values: impl IntoIterator<Item = V>,
    ) -> Result<(), Error> {
        let values = values.into_iter().map(Into::into);
        match self.body.as_mut() {
            Body::Book(book) => book.row(values),
            Body::Lines(lines) => lines.row(values),
        }
    }

    /// Writes the end of the file and gives `W` back. Without it, the file is broken.
    pub fn finish(self) -> Result<W, Error> {
        match *self.body {
            Body::Book(book) => book.finish(),
            Body::Lines(lines) => lines.finish(),
        }
    }
}
