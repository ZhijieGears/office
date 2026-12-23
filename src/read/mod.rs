//! Tables read row by row.

mod book;
mod csv;
mod detect;
mod habits;
#[cfg(feature = "formats")]
mod ods;
#[cfg(feature = "formats")]
mod page;
mod picture;
mod shared;
#[cfg(feature = "formats")]
mod xls;
#[cfg(feature = "formats")]
mod xlsb;

pub(crate) use book::{column, letters};
pub use habits::{Habits, Order, Seen};
pub use picture::Picture;

use std::borrow::Cow;
use std::io::{Read, Seek, SeekFrom};

use jiff::SignedDuration;
use jiff::civil::{Date, DateTime, Time};

use crate::compound;
use crate::error::{Error, Limit};
use crate::kind::{self, Kind};
use crate::scan::Scan;
use crate::zip::{Directory, Stream};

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
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Header {
    /// The first with something in it.
    #[default]
    First,
    /// The one with this number, from 1; what is above it is passed over.
    At(u64),
    /// The first that has all of these, in any order, whatever the case and the space in them: for files with a title or an address above. It is looked for in the first
    /// hundred rows with something in them.
    Names(Vec<String>),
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
    /// Bytes of the pictures of a sheet, together.
    pub pictures: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            rows: 1_048_576,
            columns: 16_384,
            cell: 1 << 20,
            texts: 128 << 20,
            unpacked: 2 << 30,
            pictures: 256 << 20,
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
    /// Gives every one of cells made one the value of the first, instead of leaving the others empty. A sheet is then gone through twice.
    pub repeat_merged: bool,
    /// Keeps formulas, for [`Row::formula`].
    pub formulas: bool,
    /// How a CSV file is written.
    pub csv: Csv,
}

/// What a table was read from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// A workbook, and of which kind.
    Workbook(Kind),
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
    /// Columns with formulas, in their order, and where those stand in `text`.
    formulas: Vec<(u32, u32, u32)>,
}

impl Line {
    fn clear(&mut self) {
        self.text.clear();
        self.slots.clear();
        self.formulas.clear();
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

    /// Says which row it is, by its number from 0.
    #[cfg(feature = "formats")]
    fn is(&mut self, number: u32, hidden: bool) {
        self.number = u64::from(number) + 1;
        self.line = self.number;
        self.hidden = hidden;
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

/// What is known of a workbook and of the sheet that is being read.
#[derive(Debug)]
struct Common {
    kind: Kind,
    sheets: Vec<Sheet>,
    current: usize,
    shared: shared::Shared,
    merged: Vec<Merged>,
    /// First and last of columns people do not see.
    hidden: Vec<(u32, u32)>,
}

impl Default for Common {
    fn default() -> Self {
        Self {
            kind: Kind::Xlsx,
            sheets: Vec::new(),
            current: 0,
            shared: shared::Shared::default(),
            merged: Vec::new(),
            hidden: Vec::new(),
        }
    }
}

impl Common {
    fn find(&self, pick: &Pick) -> Result<usize, Error> {
        let at = match pick {
            Pick::First => self.sheets.iter().position(|s| !s.hidden),
            Pick::At(n) => Some(*n),
            Pick::Name(name) => {
                let name = name.to_lowercase();
                let is = |s: &Sheet| s.name.to_lowercase() == name;
                self.sheets.iter().position(is)
            }
        };
        at.filter(|at| *at < self.sheets.len())
            .ok_or(Error::NoSheet)
    }

    fn open(&mut self, sheet: usize) {
        self.current = sheet;
        self.merged.clear();
        self.hidden.clear();
    }

    fn hide(&mut self, from: u32, to: u32) {
        // Files say it column by column, or for thousands that have nothing in them.
        if self.hidden.len() < 16_384 {
            self.hidden.push((from, to));
        }
    }
}

/// Cells made one whose value is to stand in all of them.
#[derive(Debug, Default)]
struct Repeats {
    /// By their first row, and how many of them were begun.
    all: Vec<Merged>,
    next: usize,
    /// Those the row being read is in, with the value of the first cell.
    open: Vec<(Merged, Slot, u32, String)>,
    /// Cells that may still be filled in.
    left: u64,
}

impl Repeats {
    fn new(merged: &[Merged], rows: u64) -> Self {
        let mut all = merged.to_vec();
        all.sort_by_key(|m| (m.rows.0, m.columns.0));
        Self {
            all,
            next: 0,
            open: Vec::new(),
            left: rows.saturating_mul(16),
        }
    }

    fn fill(&mut self, line: &mut Line) -> Result<(), Error> {
        let row = u32::try_from(line.number).unwrap_or(u32::MAX);
        self.open.retain(|(m, ..)| m.rows.1 >= row);
        while let Some(merged) = self.all.get(self.next).filter(|m| m.rows.0 <= row) {
            self.next += 1;
            // Where the first row is missing, nothing stands in it.
            if merged.rows.0 < row {
                continue;
            }
            let first = line.slots.get(merged.columns.0 as usize).copied();
            let Some((slot, style)) = first.filter(|(s, _)| !matches!(s, Slot::Empty)) else {
                continue;
            };
            let text = match slot {
                Slot::Text(a, b) | Slot::Number(a, b) | Slot::Error(a, b) => {
                    line.text.get(a as usize..b as usize).unwrap_or_default()
                }
                Slot::Empty
                | Slot::Shared(_)
                | Slot::Bool(_)
                | Slot::Date(_)
                | Slot::DateTime(_)
                | Slot::Time(_)
                | Slot::Duration(_) => "",
            };
            self.open.push((*merged, slot, style, text.to_owned()));
        }
        for (merged, slot, style, text) in &self.open {
            let from = line.text.len();
            line.text.push_str(text);
            let (a, b) = line.since(from);
            let slot = match slot {
                Slot::Text(..) => Slot::Text(a, b),
                Slot::Number(..) => Slot::Number(a, b),
                Slot::Error(..) => Slot::Error(a, b),
                Slot::Empty
                | Slot::Shared(_)
                | Slot::Bool(_)
                | Slot::Date(_)
                | Slot::DateTime(_)
                | Slot::Time(_)
                | Slot::Duration(_) => *slot,
            };
            let width = u64::from(merged.columns.1.saturating_sub(merged.columns.0)) + 1;
            self.left = self
                .left
                .checked_sub(width)
                .ok_or(Error::TooLarge(Limit::Repeats))?;
            for column in merged.columns.0..=merged.columns.1.min(16_383) {
                line.put(column as usize, slot, *style);
            }
        }
        Ok(())
    }
}

/// A row of a table, until the next one is asked for.
#[derive(Clone, Copy, Debug)]
pub struct Row<'a> {
    line: &'a Line,
    book: Option<&'a shared::Shared>,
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

    /// The formula of a cell without its `=`, if [`ReadOptions::formulas`] asked for them. A cell that has one and is empty was never reckoned by a program.
    pub fn formula(&self, column: usize) -> Option<&'a str> {
        let line = self.line;
        let at = line
            .formulas
            .partition_point(|(c, ..)| (*c as usize) < column);
        let found = line
            .formulas
            .get(at)
            .filter(|(c, ..)| *c as usize == column)?;
        line.text.get(found.1 as usize..found.2 as usize)
    }

    /// Apart from the rest, which has to be small to be fast.
    #[inline(never)]
    fn shared(&self, n: u32) -> Cell<'a> {
        let text = self.book.and_then(|b| b.texts.get(n));
        text.filter(|t| !t.is_empty())
            .map_or(Cell::Empty, Cell::Text)
    }

    #[inline]
    fn cell(&self, slot: Slot) -> Cell<'a> {
        let line = self.line;
        let text = |from: u32, to: u32| line.text.get(from as usize..to as usize);
        match slot {
            Slot::Empty => Cell::Empty,
            Slot::Text(a, b) => Cell::Text(text(a, b).unwrap_or_default()),
            Slot::Number(a, b) => Cell::Number(text(a, b).unwrap_or_default()),
            Slot::Error(a, b) => Cell::Error(text(a, b).unwrap_or_default()),
            Slot::Shared(n) => self.shared(n),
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
    #[cfg(feature = "formats")]
    Binary(xlsb::Binary<R>),
    #[cfg(feature = "formats")]
    Old(xls::Old<R>),
    #[cfg(feature = "formats")]
    Open(ods::Content<R>),
    #[cfg(feature = "formats")]
    Page(page::Page<R>),
}

impl<R: Read + Seek> Body<R> {
    fn open(mut file: R, options: &ReadOptions) -> Result<Self, Error> {
        file.seek(SeekFrom::Start(0))?;
        let mut first = Vec::new();
        file.by_ref().take(4096).read_to_end(&mut first)?;
        if first.starts_with(b"PK\x03\x04") {
            let limits = &options.limits;
            let directory = Directory::read(&mut file, kind::PARTS)?;
            let mut scan = Scan::new(Stream::new(file, limits.unpacked), limits.cell);
            return match kind::of_archive(&mut scan, &directory)? {
                kind @ (Kind::Xlsx | Kind::Xlsm | Kind::Xltx | Kind::Xltm) => {
                    book::Book::open(scan, directory, kind, options).map(Self::Book)
                }
                #[cfg(feature = "formats")]
                Kind::Xlsb => xlsb::Binary::open(scan, directory, options).map(Self::Binary),
                #[cfg(feature = "formats")]
                Kind::Ods => ods::Content::open(scan, directory, options).map(Self::Open),
                other => Err(Error::WrongKind(other)),
            };
        }
        if first.starts_with(&compound::MARK)
            || first.starts_with(&kind::BARE)
            || first.starts_with(b"PK\x05\x06")
        {
            return match kind::of(&mut file)? {
                #[cfg(feature = "formats")]
                Kind::Xls => xls::Old::open(file, options).map(Self::Old),
                other => Err(Error::WrongKind(other)),
            };
        }
        match kind::of_text(&first) {
            None => csv::Lines::open(file, options).map(Self::Lines),
            #[cfg(feature = "formats")]
            Some(kind @ (Kind::Html | Kind::SpreadsheetXml)) => {
                page::Page::open(file, kind, options).map(Self::Page)
            }
            Some(other) => Err(Error::WrongKind(other)),
        }
    }

    fn go(&mut self, sheet: &Pick) -> Result<(), Error> {
        match self {
            Self::Book(book) => book.go(sheet),
            Self::Lines(lines) => match sheet {
                Pick::First | Pick::At(0) => lines.again(),
                Pick::At(_) | Pick::Name(_) => Err(Error::NoSheet),
            },
            #[cfg(feature = "formats")]
            Self::Binary(book) => book.go(sheet),
            #[cfg(feature = "formats")]
            Self::Old(book) => book.go(sheet),
            #[cfg(feature = "formats")]
            Self::Open(book) => book.go(sheet),
            #[cfg(feature = "formats")]
            Self::Page(page) => page.go(sheet),
        }
    }

    fn next(&mut self, line: &mut Line) -> Result<bool, Error> {
        match self {
            Self::Book(book) => book.next(line),
            Self::Lines(lines) => lines.next(line),
            #[cfg(feature = "formats")]
            Self::Binary(book) => book.next(line),
            #[cfg(feature = "formats")]
            Self::Old(book) => book.next(line),
            #[cfg(feature = "formats")]
            Self::Open(book) => book.next(line),
            #[cfg(feature = "formats")]
            Self::Page(page) => page.next(line),
        }
    }

    fn common(&self) -> Option<&Common> {
        match self {
            Self::Book(book) => Some(&book.common),
            Self::Lines(_) => None,
            #[cfg(feature = "formats")]
            Self::Binary(book) => Some(&book.common),
            #[cfg(feature = "formats")]
            Self::Old(book) => Some(&book.common),
            #[cfg(feature = "formats")]
            Self::Open(book) => Some(&book.common),
            #[cfg(feature = "formats")]
            Self::Page(page) => Some(&page.common),
        }
    }

    fn into_file(self) -> R {
        match self {
            Self::Book(book) => book.scan.stream.into_file(),
            Self::Lines(lines) => lines.into_file(),
            #[cfg(feature = "formats")]
            Self::Binary(book) => book.scan.stream.into_file(),
            #[cfg(feature = "formats")]
            Self::Old(book) => book.into_file(),
            #[cfg(feature = "formats")]
            Self::Open(book) => book.scan.stream.into_file(),
            #[cfg(feature = "formats")]
            Self::Page(page) => page.into_file(),
        }
    }
}

/// Reads an Excel workbook or a CSV file, whichever it is, row by row. In memory are the row being looked at and the texts a
/// workbook keeps in one place.
#[derive(Debug)]
pub struct Reader<R> {
    body: Box<Body<R>>,
    line: Line,
    header: Vec<String>,
    /// Which row that is, to find it again.
    head: Header,
    limits: Limits,
    rows: u64,
    repeats: Option<Repeats>,
}

impl<R: Read + Seek> Reader<R> {
    /// Opens a table and reads its header. What it is, is told by what is in it.
    pub fn open(file: R, options: &ReadOptions) -> Result<Self, Error> {
        let body = Body::open(file, options)?;
        let limits = options.limits;
        let mut reader = Self {
            body: Box::new(body),
            line: Line::default(),
            header: Vec::new(),
            head: options.header.clone(),
            limits,
            rows: 0,
            repeats: options.repeat_merged.then(Repeats::default),
        };
        reader.head()?;
        Ok(reader)
    }

    /// Goes to another sheet of the workbook, or to its beginning again. What was read once is not read again.
    pub fn sheet(&mut self, sheet: &Pick, header: Header) -> Result<(), Error> {
        self.body.go(sheet)?;
        self.head = header;
        self.head()
    }

    fn head(&mut self) -> Result<(), Error> {
        self.header.clear();
        self.rows = 0;
        if self.repeats.is_some() {
            let merged = self.common().map_or(&[][..], |c| &c.merged);
            self.repeats = Some(Repeats::new(merged, self.limits.rows));
        }
        let wanted: Vec<String> = match &self.head {
            Header::None => return Ok(()),
            Header::Names(names) => names.iter().map(|n| same(n)).collect(),
            Header::First | Header::At(_) => Vec::new(),
        };
        let mut seen = 0;
        while self.advance()? {
            seen += 1;
            if let Header::At(n) = self.head {
                match self.line.number.cmp(&n) {
                    std::cmp::Ordering::Less => continue,
                    std::cmp::Ordering::Equal => {}
                    std::cmp::Ordering::Greater => break,
                }
            }
            if !wanted.is_empty() {
                let there: Vec<String> = self.row().iter().map(|c| same(&c.text())).collect();
                if !wanted.iter().all(|w| there.contains(w)) {
                    if seen == 100 {
                        break;
                    }
                    continue;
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
        if let Body::Lines(lines) = self.body.as_ref() {
            return lines.source();
        }
        Source::Workbook(self.common().map_or(Kind::Other, |c| c.kind))
    }

    /// The sheets there are, in their order. Those that hold only a chart are not among them.
    pub fn sheets(&self) -> &[Sheet] {
        if let Body::Lines(lines) = self.body.as_ref() {
            return &lines.sheets;
        }
        self.common().map_or(&[], |c| &c.sheets)
    }

    /// Which of the sheets is being read.
    pub fn current(&self) -> usize {
        self.common().map_or(0, |c| c.current)
    }

    /// The names of the columns without the space around them; empty with [`Header::None`]. One may be empty, or there twice.
    pub fn header(&self) -> &[String] {
        &self.header
    }

    /// The first column of a name, whatever the case and the space in it: `unit price` finds `Unit\nPrice`.
    pub fn column(&self, name: &str) -> Option<usize> {
        let name = same(name);
        self.header.iter().position(|h| same(h) == name)
    }

    /// Whether people do not see a column. Known once the first row is read, or the header is.
    pub fn is_column_hidden(&self, column: usize) -> bool {
        let is = |(from, to): &(u32, u32)| (*from as usize..=*to as usize).contains(&column);
        self.common().is_some_and(|c| c.hidden.iter().any(is))
    }

    /// Cells made one in this sheet: known once its rows are all read, as the file has them behind the rows; from the beginning with
    /// [`ReadOptions::repeat_merged`].
    pub fn merged(&self) -> &[Merged] {
        self.common().map_or(&[], |c| &c.merged)
    }

    /// The pictures of this sheet, by the cell their upper left corner is in or that they are put into. Then the sheet begins again: its first row comes next.
    pub fn pictures(&mut self) -> Result<Vec<Picture>, Error> {
        let most = self.limits.pictures;
        let Body::Book(book) = self.body.as_mut() else {
            return Ok(Vec::new());
        };
        let (all, sheet) = (picture::pictures(book, most)?, book.common.current);
        self.sheet(&Pick::At(sheet), self.head.clone())?;
        Ok(all)
    }

    fn common(&self) -> Option<&Common> {
        self.body.common()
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
            if !self.body.next(&mut self.line)? {
                return Ok(false);
            }
            // Nearly every file has them in order already.
            self.line.formulas.sort_by_key(|(column, ..)| *column);
            if let Some(repeats) = &mut self.repeats {
                repeats.fill(&mut self.line)?;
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
            if len > 0 || !self.line.formulas.is_empty() {
                return Ok(true);
            }
        }
    }

    fn row(&self) -> Row<'_> {
        Row {
            line: &self.line,
            book: self.common().map(|c| &c.shared),
        }
    }

    /// Gives the file back.
    pub fn into_inner(self) -> R {
        self.body.into_file()
    }
}

/// A name without what does not tell it from others: the case, and how much space of what sort is in it.
fn same(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().collect();
    words.join(" ").to_lowercase()
}
