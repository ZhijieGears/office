//! Tables written row by row.

pub(crate) mod behind;
mod book;
pub(crate) mod csv;
mod rules;
mod style;

pub use behind::{Chart, ChartKind};
pub(crate) use book::{LINKS, ROWS, TEXT, characters, leads, letters, wide};
pub(crate) use rules::kept;
pub use rules::{Check, When};
pub(crate) use style::formats;
pub use style::{Align, Border, Style};

use std::io::Write;

use jiff::SignedDuration;
use jiff::civil::{Date, DateTime, Time};

use crate::error::Error;
use rules::Shade;

pub(crate) const HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
pub(crate) const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
pub(crate) const OFFICE: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
pub(crate) const PACKAGE: &str = "http://schemas.openxmlformats.org/package/2006";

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
    /// A formula as Excel keeps it, in English and with commas between its arguments, and what it comes to: `Formula("B2*C2", &Value::Int(6))`. Never put a text of
    /// somebody else into one. Only the value in a CSV file.
    Formula(&'a str, &'a Value<'a>),
    /// A PNG, JPEG or GIF, as large as fits the cell. Nothing in a CSV file.
    Picture(&'a [u8]),
    /// A value that looks otherwise than its column.
    Styled(&'a Value<'a>, &'a Style),
    /// A value with a note that people see when they point at it.
    Noted(&'a Value<'a>, &'a str),
    /// A value whose cell covers so many rows and columns. What it covers has to be left empty.
    Over(&'a Value<'a>, u32, usize),
}

impl<'a> Value<'a> {
    /// The value without what is around it.
    pub(crate) fn bare(self) -> Self {
        let mut value = self;
        // Nobody wraps deeper; a value cannot hold itself.
        while let Self::Formula(_, inner)
        | Self::Styled(inner, _)
        | Self::Noted(inner, _)
        | Self::Over(inner, _, _) = value
        {
            value = *inner;
        }
        value
    }
}

impl<'a> From<&'a str> for Value<'a> {
    fn from(s: &'a str) -> Self {
        Self::Text(s)
    }
}

impl<'a> From<&Value<'a>> for Value<'a> {
    fn from(value: &Value<'a>) -> Self {
        *value
    }
}

impl<'a, T: Into<Value<'a>>> From<Option<T>> for Value<'a> {
    fn from(value: Option<T>) -> Self {
        value.map_or(Self::Empty, Into::into)
    }
}

/// What stands below a column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Total {
    /// All numbers together. Amounts of one column have to be in one currency.
    Sum,
    /// Their mean.
    Average,
    /// How many cells have something in them.
    Count,
    /// The smallest number.
    Least,
    /// The largest.
    Most,
}

/// A column: its name, how what is in it looks, and what people may type into it. What it holds is up to each value.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Column {
    pub(crate) name: String,
    pub(crate) under: Option<String>,
    pub(crate) decimals: Option<u8>,
    pub(crate) currency: bool,
    pub(crate) style: Style,
    pub(crate) width: Option<f64>,
    pub(crate) hidden: bool,
    pub(crate) level: u8,
    pub(crate) choices: Vec<String>,
    pub(crate) check: Option<Check>,
    pub(crate) help: Option<String>,
    pub(crate) refusal: Option<String>,
    pub(crate) input: bool,
    pub(crate) total: Option<Total>,
    pub(crate) when: Vec<(When, Style)>,
    pub(crate) shade: Option<Shade>,
}

impl Column {
    /// A column of this name.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            ..Self::default()
        }
    }

    /// Puts a name above it that it shares with its neighbours: `January` over `Pieces` and `Amount`.
    #[must_use]
    pub fn under(mut self, name: impl Into<String>) -> Self {
        self.under = Some(name.into());
        self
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
        self.style.format = Some(format.into());
        self
    }

    /// Breaks long texts into lines.
    #[must_use]
    pub fn wrap(mut self) -> Self {
        self.style.wrap = true;
        self
    }

    /// How its cells look, its name not.
    #[must_use]
    pub fn style(mut self, style: Style) -> Self {
        self.style = style.over(&self.style);
        self
    }

    /// Makes it so many digits wide, at most 255; without, as wide as its longest text among the first thousand rows, from 8 to 60.
    #[must_use]
    pub fn width(mut self, digits: f64) -> Self {
        self.width = Some(digits);
        self
    }

    /// People do not see it until they ask for it.
    #[must_use]
    pub fn hidden(mut self) -> Self {
        self.hidden = true;
        self
    }

    /// Can be folded away together with its neighbours of the same level, 1 to 7.
    #[must_use]
    pub fn level(mut self, level: u8) -> Self {
        self.level = level.min(7);
        self
    }

    /// Offers these to who types into the column, and refuses others.
    #[must_use]
    pub fn choices<S: Into<String>>(mut self, choices: impl IntoIterator<Item = S>) -> Self {
        self.choices = choices.into_iter().map(Into::into).collect();
        self
    }

    /// Refuses what does not fit when it is typed; not when it is pasted.
    #[must_use]
    pub fn check(mut self, check: Check) -> Self {
        self.check = Some(check);
        self
    }

    /// Says this beside the cell while somebody types into it; at most 255 characters.
    #[must_use]
    pub fn help(mut self, text: impl Into<String>) -> Self {
        self.help = Some(text.into());
        self
    }

    /// Says this when something is refused; at most 225 characters. Without, Excel says it in its own words.
    #[must_use]
    pub fn refusal(mut self, text: impl Into<String>) -> Self {
        self.refusal = Some(text.into());
        self
    }

    /// Lets people type into it though the sheet is protected.
    #[must_use]
    pub fn input(mut self) -> Self {
        self.input = true;
        self
    }

    /// Puts a total below its last row: a formula with its value, that counts only the rows a filter leaves.
    #[must_use]
    pub fn total(mut self, total: Total) -> Self {
        self.total = Some(total);
        self
    }

    /// Lets some of its cells stand out. Of several, the first that fits is the strongest.
    #[must_use]
    pub fn when(mut self, when: When, style: Style) -> Self {
        self.when.push((when, style));
        self
    }

    /// Shows how large each number is by a bar of this colour behind it.
    #[must_use]
    pub fn bars(mut self, color: u32) -> Self {
        self.shade = Some(Shade::Bars(color));
        self
    }

    /// Colours each cell between these two, from the smallest number to the largest.
    #[must_use]
    pub fn shades(mut self, least: u32, most: u32) -> Self {
        self.shade = Some(Shade::Between(least, most));
        self
    }
}

/// What a workbook is on paper.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paper {
    /// 297 by 420 mm.
    A3,
    /// 210 by 297 mm.
    A4,
    /// 148 by 210 mm.
    A5,
    /// 8.5 by 11 inches.
    Letter,
    /// 8.5 by 14 inches.
    Legal,
}

/// How a sheet is printed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Print {
    /// The paper; if not said, that of the reader's printer.
    pub paper: Option<Paper>,
    /// Lying instead of standing.
    pub landscape: bool,
    /// Makes it so small that all columns are on one page.
    pub one_wide: bool,
    /// The names of the columns stand on every page.
    pub repeat: bool,
    /// Above each page, in Excel's codes: `&L`, `&C` and `&R` begin what is left, in the middle and right, `&P` is the page, `&N` how many there are, `&D` the day, `&A` the
    /// sheet, `&&` a `&`. At most 255 characters.
    pub header: String,
    /// The same below.
    pub footer: String,
}

impl Default for Print {
    fn default() -> Self {
        Self {
            paper: None,
            landscape: false,
            one_wide: false,
            repeat: true,
            header: String::new(),
            footer: String::new(),
        }
    }
}

/// A sheet to be written. A name alone does for most: [`Writer::sheet`] takes that as well.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SheetOptions {
    /// 1 to 31 characters, none of them `[ ] : * ? / \`, no `'` at its ends, and there once whatever the case.
    pub name: String,
    /// Lines above the names of the columns, the first in large letters: what this is, from when to when.
    pub titles: Vec<String>,
    /// How the names of the columns look; bold if not said.
    pub header: Style,
    /// Keeps the names of the columns in sight.
    pub freeze: bool,
    /// Keeps so many columns in sight as well.
    pub freeze_columns: usize,
    /// Lets people filter by each column.
    pub filter: bool,
    /// Makes it a table of Excel: striped, and it grows when people write below it. Every column has to have a name of its own.
    pub table: bool,
    /// What stands in front of the totals, in the first column without one.
    pub total: String,
    /// Rows where a formula is true look like this. `{row}` in it is the row: `AND(C{row}<TODAY(),D{row}="open")`.
    pub when: Vec<(String, Style)>,
    /// Charts of its columns.
    pub charts: Vec<Chart>,
    /// Lets people change only what [`Column::input`] says. It keeps them from slips, not from wanting to.
    pub protect: bool,
    /// Asks for this before the protection is taken off.
    pub password: Option<String>,
    /// People do not see it until they ask for it.
    pub hidden: bool,
    /// Columns go from right to left, for Arabic and Hebrew.
    pub right_to_left: bool,
    /// Rows that can be folded away belong to the one above them, not to the one below.
    pub summary_above: bool,
    /// How it is printed.
    pub print: Print,
}

impl Default for SheetOptions {
    fn default() -> Self {
        Self {
            name: String::new(),
            titles: Vec::new(),
            header: Style {
                bold: true,
                ..Style::default()
            },
            freeze: true,
            freeze_columns: 0,
            filter: true,
            table: false,
            total: String::new(),
            when: Vec::new(),
            charts: Vec::new(),
            protect: false,
            password: None,
            hidden: false,
            right_to_left: false,
            summary_above: false,
            print: Print::default(),
        }
    }
}

impl From<&str> for SheetOptions {
    fn from(name: &str) -> Self {
        Self::from(name.to_owned())
    }
}

impl From<&String> for SheetOptions {
    fn from(name: &String) -> Self {
        Self::from(name.to_owned())
    }
}

impl From<String> for SheetOptions {
    fn from(name: String) -> Self {
        Self {
            name,
            ..Self::default()
        }
    }
}

/// What is said of a whole row.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RowOptions {
    /// How its cells look, up to the last column.
    pub style: Style,
    /// Can be folded away together with its neighbours of the same level, 1 to 7.
    pub level: u8,
    /// People do not see it until they ask for it.
    pub hidden: bool,
    /// Its height in points; as high as its texts if not said, 60 with a picture.
    pub height: Option<f64>,
}

/// How a workbook is written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkbookOptions {
    /// How hard it is packed, 1 to 9. Behind 3 it takes twice as long or more for a twentieth less.
    pub level: u32,
    /// Shows days and times as the country of each reader writes them; else as `2026-03-05`.
    pub local_dates: bool,
    /// What it is called, for the properties of the file.
    pub title: Option<String>,
    /// Who made it, for the properties of the file.
    pub creator: Option<String>,
    /// When, in UTC, for the properties of the file.
    pub created: Option<DateTime>,
}

impl Default for WorkbookOptions {
    fn default() -> Self {
        Self {
            level: 3,
            local_dates: false,
            title: None,
            creator: None,
            created: None,
        }
    }
}

/// How a CSV file is written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CsvOptions {
    /// What stands between the columns: an ASCII character, but no letter, digit, quote, line end, `+`, `-` or `.`.
    pub delimiter: u8,
    /// A name of the Encoding Standard. UTF-8 has its mark in front, without which Excel takes it for something else.
    pub encoding: String,
    /// Whether UTF-8 has that mark.
    pub mark: bool,
    /// Puts `'` in front of a text that begins with `=`, `+`, `-`, `@`, their full-width forms, a tab or a line end, or any other control character, which spreadsheets would reckon as a formula.
    pub guard: bool,
    /// What stands before the decimals of numbers and amounts, `.` or `,`: Excel reads a file as its own country writes, `,` in most of Europe, and then `;` between the columns.
    pub decimal: u8,
    /// Puts quotes around every cell, for programs that want them.
    pub quote_all: bool,
}

impl Default for CsvOptions {
    fn default() -> Self {
        Self {
            delimiter: b',',
            encoding: "utf-8".to_owned(),
            mark: true,
            guard: true,
            decimal: b'.',
            quote_all: false,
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

    /// Begins a sheet with a row of the names of its columns; the one before it is done. A CSV file has only one, of which only the columns are
    /// used.
    pub fn sheet(
        &mut self,
        sheet: impl Into<SheetOptions>,
        columns: Vec<Column>,
    ) -> Result<(), Error> {
        match self.body.as_mut() {
            Body::Book(book) => book.sheet(sheet.into(), columns),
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
            Body::Book(book) => book.row(None, values),
            Body::Lines(lines) => lines.row(values),
        }
    }

    /// Writes a row that is said something of. A CSV file has only its values.
    pub fn row_with<'v, V: Into<Value<'v>>>(
        &mut self,
        options: &RowOptions,
        values: impl IntoIterator<Item = V>,
    ) -> Result<(), Error> {
        let values = values.into_iter().map(Into::into);
        match self.body.as_mut() {
            Body::Book(book) => book.row(Some(options), values),
            Body::Lines(lines) => lines.row(values),
        }
    }

    /// The number the next row will have, for formulas; 0 before the first sheet.
    pub fn next_row(&self) -> u64 {
        match self.body.as_ref() {
            Body::Book(book) => book.next_row(),
            Body::Lines(lines) => lines.next_row(),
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
