//! Tables read row by row.

mod book;
mod csv;
mod detect;

pub(crate) use book::letters;

use std::borrow::Cow;
use std::io::{Read, Seek, SeekFrom};

use jiff::SignedDuration;
use jiff::civil::{Date, DateTime, Time};

use crate::error::{Error, Limit};

/// What is in a cell. A text or a number lives as long as its row.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Cell<'a> {
    /// Nothing, or a text without a character.
    #[default]
    Empty,
    /// A text as it stands there, spaces and all. All a CSV file has.
    Text(&'a str),
    /// A number as a decimal is written: `-12.5`. At most 15 digits that count, as workbooks show them; whole numbers up to 2^53 in full.
    Number(&'a str),
    /// True or false.
    Bool(bool),
    /// A day.
    Date(Date),
    /// A day and a time by the clock on the wall: a workbook knows no time zones.
    DateTime(DateTime),
    /// A time of day.
    Time(Time),
    /// Hours that go on past 24.
    Duration(SignedDuration),
    /// What a formula came to instead of a value: `#N/A`, `#REF!`.
    Error(&'a str),
}

impl<'a> Cell<'a> {
    /// Whether nothing is in it, or only space.
    pub fn is_blank(&self) -> bool {
        match self {
            Self::Empty => true,
            Self::Text(s) => s.trim().is_empty(),
            Self::Number(_)
            | Self::Bool(_)
            | Self::Date(_)
            | Self::DateTime(_)
            | Self::Time(_)
            | Self::Duration(_)
            | Self::Error(_) => false,
        }
    }

    /// The words of it: `2026-03-05`, `2026-03-05T08:30:00`, `true`, `PT36H`; empty for an empty one.
    pub fn text(&self) -> Cow<'a, str> {
        match self {
            Self::Empty => "".into(),
            Self::Text(s) | Self::Number(s) | Self::Error(s) => (*s).into(),
            Self::Bool(yes) => if *yes { "true" } else { "false" }.into(),
            Self::Date(day) => day.to_string().into(),
            Self::DateTime(at) => at.to_string().into(),
            Self::Time(at) => at.to_string().into(),
            Self::Duration(long) => long.to_string().into(),
        }
    }
}

/// Which sheet of a workbook. A CSV file has one, without a name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Pick {
    /// The first that is not hidden.
    #[default]
    First,
    /// By its place, from 0, hidden ones too.
    At(usize),
    /// By its name, whatever the case.
    Name(String),
}

/// Which row says what the columns are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Header {
    /// The first with something in it.
    #[default]
    First,
    /// The one with this number, from 1; what is above it is passed over.
    At(u64),
    /// None does: every row is a row.
    None,
}

/// How much is read before it is refused. A file from outside may say anything.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Rows with something in them, the header not counted.
    pub rows: u64,
    /// Columns up to the last with something in it.
    pub columns: usize,
    /// Bytes of one cell, at least 65536.
    pub cell: usize,
    /// Bytes of the texts a workbook keeps in one place: all of them are in memory while it is read.
    pub texts: usize,
    /// Bytes all that is read has once unpacked.
    pub unpacked: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            rows: 1_048_576,
            columns: 16_384,
            cell: 1 << 20,
            texts: 128 << 20,
            unpacked: 2 << 30,
        }
    }
}

/// What is known of a CSV file; what is not is found out.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Csv {
    /// A name of the Encoding Standard: `utf-8`, `gb18030`, `windows-1252`.
    pub encoding: Option<String>,
    /// What stands between the columns; an ASCII character.
    pub delimiter: Option<u8>,
    /// What stands around a cell that has a delimiter in it; `"` if not said.
    pub quote: Option<u8>,
    /// What stands before a quote that is part of the text, besides a second quote.
    pub escape: Option<u8>,
    /// The country the file is from as in a domain name, `cn` or `jp`: helps where few letters could be in several encodings.
    pub country: Option<String>,
    /// Puts U+FFFD where bytes are nothing in the encoding, instead of refusing the file.
    pub lossy: bool,
}

/// How to read a table.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReadOptions {
    /// Which sheet.
    pub sheet: Pick,
    /// Which row has the names.
    pub header: Header,
    /// How much at most.
    pub limits: Limits,
    /// How a CSV file is written.
    pub csv: Csv,
}

/// What a table was read from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// An Excel workbook.
    Workbook,
    /// A text file.
    Csv {
        /// The encoding by its name in the Encoding Standard.
        encoding: &'static str,
        /// What stands between the columns.
        delimiter: u8,
    },
}

/// A sheet of a workbook.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sheet {
    /// Its name; empty for a CSV file.
    pub name: String,
    /// Whether people do not see it.
    pub hidden: bool,
}

/// Cells made one. Only the first has something in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Merged {
    /// First and last row, from 1.
    pub rows: (u32, u32),
    /// First and last column, from 0.
    pub columns: (u32, u32),
}

#[derive(Clone, Copy, Debug)]
enum Slot {
    Empty,
    Text(u32, u32),
    Shared(u32),
    Number(u32, u32),
    Error(u32, u32),
    Bool(bool),
    Date(Date),
    DateTime(DateTime),
    Time(Time),
    Duration(SignedDuration),
}

/// The row being looked at; its buffers are used again for the next.
#[derive(Debug, Default)]
struct Line {
    number: u64,
    line: u64,
    hidden: bool,
    text: String,
    slots: Vec<(Slot, u32)>,
}

impl Line {
    fn clear(&mut self) {
        self.text.clear();
        self.slots.clear();
        self.hidden = false;
    }

    fn put(&mut self, column: usize, slot: Slot, style: u32) {
        if self.slots.len() <= column {
            self.slots.resize(column + 1, (Slot::Empty, 0));
        }
        if let Some(to) = self.slots.get_mut(column) {
            *to = (slot, style);
        }
    }

    /// The place of what was put into `text` since it was so long.
    fn since(&self, from: usize) -> (u32, u32) {
        (from as u32, self.text.len() as u32)
    }
}

/// The texts a workbook keeps in one place, one behind the other.
#[derive(Debug, Default)]
struct Texts {
    all: String,
    ends: Vec<u32>,
}

impl Texts {
    fn get(&self, n: u32) -> Option<&str> {
        let n = n as usize;
        let end = *self.ends.get(n)?;
        let from = n.checked_sub(1).and_then(|n| self.ends.get(n)).copied();
        self.all.get(from.unwrap_or(0) as usize..end as usize)
    }
}

/// A row of a table, until the next one is asked for.
#[derive(Clone, Copy, Debug)]
pub struct Row<'a> {
    line: &'a Line,
    book: Option<&'a book::Shared>,
}

impl<'a> Row<'a> {
    /// The number a spreadsheet shows at its side: the first is 1, empty ones count.
    pub fn number(&self) -> u64 {
        self.line.number
    }

    /// The line of a CSV file it begins in, from 1: another than its number where cells have line breaks in them. For a workbook, the number.
    pub fn line(&self) -> u64 {
        self.line.line
    }

    /// Whether people do not see it, by hand or because a filter hides it.
    pub fn is_hidden(&self) -> bool {
        self.line.hidden
    }

    /// Columns up to the last with more than space in it, whether the header has a name for them or not. Rows of one table differ.
    pub fn len(&self) -> usize {
        self.line.slots.len()
    }

    /// Never, for a row that was read.
    pub fn is_empty(&self) -> bool {
        self.line.slots.is_empty()
    }

    /// The cell in a column, from 0; empty behind the last.
    pub fn get(&self, column: usize) -> Cell<'a> {
        let slot = self.line.slots.get(column);
        slot.map_or(Cell::Empty, |(slot, _)| self.cell(*slot))
    }

    /// All cells, up to the last with something in it.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = Cell<'a>> + use<'a> {
        let row = *self;
        self.line.slots.iter().map(move |(slot, _)| row.cell(*slot))
    }

    /// The number format of a cell as the workbook writes it: `0.00%`, `00000`. Empty where there is none, for a cell with nothing in it, and for the built-in ones
    /// that look different in every country.
    pub fn format(&self, column: usize) -> &'a str {
        let style = self.line.slots.get(column).map(|(_, style)| *style);
        match (self.book, style) {
            (Some(book), Some(style)) => book.format(style),
            _ => "",
        }
    }

    fn cell(&self, slot: Slot) -> Cell<'a> {
        let line = self.line;
        let text = |from: u32, to: u32| line.text.get(from as usize..to as usize);
        match slot {
            Slot::Empty => Cell::Empty,
            Slot::Text(a, b) => Cell::Text(text(a, b).unwrap_or_default()),
            Slot::Number(a, b) => Cell::Number(text(a, b).unwrap_or_default()),
            Slot::Error(a, b) => Cell::Error(text(a, b).unwrap_or_default()),
            Slot::Shared(n) => self
                .book
                .and_then(|b| b.texts.get(n))
                .map_or(Cell::Empty, Cell::Text),
            Slot::Bool(yes) => Cell::Bool(yes),
            Slot::Date(day) => Cell::Date(day),
            Slot::DateTime(at) => Cell::DateTime(at),
            Slot::Time(at) => Cell::Time(at),
            Slot::Duration(long) => Cell::Duration(long),
        }
    }
}

#[derive(Debug)]
#[allow(
    clippy::large_enum_variant,
    reason = "there is one of them for a whole file"
)]
enum Body<R> {
    Book(book::Book<R>),
    Lines(csv::Lines<R>),
}

/// Reads an Excel workbook or a CSV file, whichever it is, row by row. In memory are the row being looked at and the texts a
/// workbook keeps in one place.
#[derive(Debug)]
pub struct Reader<R> {
    body: Box<Body<R>>,
    line: Line,
    header: Vec<String>,
    limits: Limits,
    rows: u64,
}

impl<R: Read + Seek> Reader<R> {
    /// Opens a table and reads its header. What it is, is told by what is in it.
    pub fn open(mut file: R, options: &ReadOptions) -> Result<Self, Error> {
        file.seek(SeekFrom::Start(0))?;
        let mut first = [0; 8];
        let mut got = 0;
        while let Some(room) = first.get_mut(got..).filter(|r| !r.is_empty()) {
            match file.read(room)? {
                0 => break,
                n => got += n,
            }
        }
        let limits = options.limits;
        let body = if first.starts_with(b"PK\x03\x04") {
            Body::Book(book::Book::open(file, options)?)
        } else if first == crate::kind::COMPOUND {
            return Err(Error::WrongKind(crate::kind::of(&mut file)?));
        } else {
            Body::Lines(csv::Lines::open(file, options)?)
        };
        let mut reader = Self {
            body: Box::new(body),
            line: Line::default(),
            header: Vec::new(),
            limits,
            rows: 0,
        };
        reader.head(options.header)?;
        Ok(reader)
    }

    /// Goes to another sheet of the workbook, or to its beginning again. What was read once is not read again.
    pub fn sheet(&mut self, sheet: &Pick, header: Header) -> Result<(), Error> {
        match self.body.as_mut() {
            Body::Book(book) => book.go(sheet)?,
            Body::Lines(lines) => match sheet {
                Pick::First | Pick::At(0) => lines.again()?,
                Pick::At(_) | Pick::Name(_) => return Err(Error::NoSheet),
            },
        }
        self.head(header)
    }

    fn head(&mut self, header: Header) -> Result<(), Error> {
        self.header.clear();
        self.rows = 0;
        if header == Header::None {
            return Ok(());
        }
        while self.advance()? {
            if let Header::At(n) = header {
                match self.line.number.cmp(&n) {
                    std::cmp::Ordering::Less => continue,
                    std::cmp::Ordering::Equal => {}
                    std::cmp::Ordering::Greater => break,
                }
            }
            let names = self.row().iter().map(|c| c.text().trim().to_owned());
            self.header = names.collect();
            while self.header.last().is_some_and(String::is_empty) {
                self.header.pop();
            }
            return Ok(());
        }
        Err(Error::NoHeader)
    }

    /// What was read: a workbook, or a text file and how it is written.
    pub fn source(&self) -> Source {
        match self.body.as_ref() {
            Body::Book(_) => Source::Workbook,
            Body::Lines(lines) => lines.source(),
        }
    }

    /// The sheets there are, in their order. Those that hold only a chart are not among them.
    pub fn sheets(&self) -> &[Sheet] {
        match self.body.as_ref() {
            Body::Book(book) => &book.sheets,
            Body::Lines(lines) => &lines.sheets,
        }
    }

    /// Which of the sheets is being read.
    pub fn current(&self) -> usize {
        match self.body.as_ref() {
            Body::Book(book) => book.current,
            Body::Lines(_) => 0,
        }
    }

    /// The names of the columns without the space around them; empty with [`Header::None`]. One may be empty, or there twice.
    pub fn header(&self) -> &[String] {
        &self.header
    }

    /// The first column of a name, exactly.
    pub fn column(&self, name: &str) -> Option<usize> {
        self.header.iter().position(|h| h == name)
    }

    /// Cells made one in this sheet: known once its rows are all read, as the file has them behind the rows.
    pub fn merged(&self) -> &[Merged] {
        match self.body.as_ref() {
            Body::Book(book) => &book.merged,
            Body::Lines(_) => &[],
        }
    }

    /// The next row with something in it.
    #[allow(clippy::should_implement_trait, reason = "a row borrows the reader")]
    pub fn next(&mut self) -> Result<Option<Row<'_>>, Error> {
        if !self.advance()? {
            return Ok(None);
        }
        self.rows += 1;
        if self.rows > self.limits.rows {
            return Err(Error::TooLarge(Limit::Rows));
        }
        Ok(Some(self.row()))
    }

    fn advance(&mut self) -> Result<bool, Error> {
        loop {
            let there = match self.body.as_mut() {
                Body::Book(book) => book.next(&mut self.line)?,
                Body::Lines(lines) => lines.next(&mut self.line)?,
            };
            if !there {
                return Ok(false);
            }
            let mut len = self.line.slots.len();
            let row = self.row();
            while len > 0 && row.get(len - 1).is_blank() {
                len -= 1;
            }
            if len > self.limits.columns {
                return Err(Error::TooLarge(Limit::Columns));
            }
            self.line.slots.truncate(len);
            if len > 0 {
                return Ok(true);
            }
        }
    }

    fn row(&self) -> Row<'_> {
        Row {
            line: &self.line,
            book: match self.body.as_ref() {
                Body::Book(book) => Some(&book.shared),
                Body::Lines(_) => None,
            },
        }
    }

    /// Gives the file back.
    pub fn into_inner(self) -> R {
        match *self.body {
            Body::Book(book) => book.scan.stream.into_file(),
            Body::Lines(lines) => lines.into_file(),
        }
    }
}
