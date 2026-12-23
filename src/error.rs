use std::fmt;

/// Which bound was passed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Limit {
    /// Parts in the archive a file is.
    Parts,
    /// Bytes the parts have once unpacked, together.
    Unpacked,
    /// Bytes of the texts a workbook keeps in one place.
    Texts,
    /// Bytes of one cell.
    Cell,
    /// Rows that have something in them.
    Rows,
    /// Columns.
    Columns,
    /// Repeated rows, paragraphs and texts of one filling; cells filled in because they are made one.
    Repeats,
    /// Elements of a document inside one another.
    Depth,
    /// Bytes of the pictures of a sheet.
    Pictures,
    /// How often a password is to be hashed before it opens the file.
    Turns,
    /// Bytes that are written.
    Output,
}

impl Limit {
    /// Its name in small letters.
    pub fn code(self) -> &'static str {
        match self {
            Self::Parts => "parts",
            Self::Unpacked => "unpacked",
            Self::Texts => "texts",
            Self::Cell => "cell",
            Self::Rows => "rows",
            Self::Columns => "columns",
            Self::Repeats => "repeats",
            Self::Depth => "depth",
            Self::Pictures => "pictures",
            Self::Turns => "turns",
            Self::Output => "output",
        }
    }
}

/// What is wrong with a value that was to be written.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Wrong {
    /// The text of a number is not one: digits, at most one point, at most a minus before them.
    Number,
    /// A currency is three capital letters.
    Currency,
    /// More than the 32767 characters a cell of a workbook holds.
    Long,
    /// The encoding asked for has no such character.
    Character,
    /// More values than columns, a chart of a column that is not there, or a cell that no sheet has.
    Columns,
    /// A cell that covers what is not empty, is covered already or goes beyond the last column; or any in a table.
    Covered,
    /// No PNG, JPEG or GIF.
    Picture,
    /// One of several cells that one formula fills together.
    Array,
    /// The name of a column of an Excel table, which the table knows by heart.
    Header,
    /// More than the 64000 different looks a workbook can have.
    Styles,
    /// A number format with a quote or a bracket that never ends, with more than four parts or more than 255 characters.
    Format,
    /// A width or height that is no number, or less than nothing.
    Size,
    /// What the total of its column would leave out: a number that takes more than 15 digits, or a day before 1900.
    Total,
    /// An address a cell cannot lead to: not `http`, `https` or `mailto`, longer than 2079 characters, or one more than the 65530 a sheet may have.
    Link,
}

impl Wrong {
    /// Its name in small letters.
    pub fn code(self) -> &'static str {
        match self {
            Self::Number => "number",
            Self::Currency => "currency",
            Self::Long => "long",
            Self::Character => "character",
            Self::Columns => "columns",
            Self::Covered => "covered",
            Self::Picture => "picture",
            Self::Array => "array",
            Self::Header => "header",
            Self::Styles => "styles",
            Self::Format => "format",
            Self::Size => "size",
            Self::Total => "total",
            Self::Link => "link",
        }
    }
}

/// Why something could not be done. [`Error::code`] is what programs go by.
#[derive(Debug)]
pub enum Error {
    /// Reading or writing the bytes themselves went wrong.
    Io(std::io::Error),
    /// The file is whole, but of a kind that is not read here.
    WrongKind(crate::Kind),
    /// The file is cut off, changed or was never what it says; `part` is the part of the archive, empty for the archive itself.
    Damaged {
        /// Name of the part.
        part: String,
    },
    /// The password does not open the file.
    Password,
    /// More than was allowed.
    TooLarge(Limit),
    /// A text file has bytes that are nothing in its encoding.
    BadText {
        /// Line of the file, from 1.
        line: u64,
    },
    /// A quote that is never closed.
    OpenQuote {
        /// Line of the file where it opens, from 1.
        line: u64,
    },
    /// No encoding is called that.
    UnknownEncoding(String),
    /// A character that cannot be what this option of a CSV file is for, as a letter between the columns.
    BadOption(&'static str),
    /// There is no such sheet, or none at all.
    NoSheet,
    /// The table has no row of names.
    NoHeader,
    /// A name no sheet can have, or one there is already.
    BadName(String),
    /// A value that cannot be written.
    BadValue {
        /// Row in the sheet or file, from 1.
        row: u64,
        /// Column, from 0.
        column: usize,
        /// What is wrong with it.
        wrong: Wrong,
    },
    /// A template with linked files or embedded objects, or a field that fetches something.
    Refused {
        /// Name of the part.
        part: String,
    },
    /// Something is wrong with the marks of a template; this is the first.
    #[cfg(feature = "template")]
    BadTemplate(Box<crate::Problem>),
    /// What was given for a mark does not fit it.
    BadData {
        /// The mark as it stands in the template.
        mark: String,
        /// Which rows of the lists around the mark were being filled in, from 1, the outermost list first.
        rows: Vec<usize>,
    },
}

impl Error {
    pub(crate) fn damaged(part: &str) -> Self {
        Self::Damaged {
            part: part.to_owned(),
        }
    }

    /// What it is called: never changes once published.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Io(_) => "io",
            Self::WrongKind(_) => "wrong_kind",
            Self::Damaged { .. } => "damaged",
            Self::Password => "password",
            Self::TooLarge(_) => "too_large",
            Self::BadText { .. } => "bad_text",
            Self::OpenQuote { .. } => "open_quote",
            Self::UnknownEncoding(_) => "unknown_encoding",
            Self::BadOption(_) => "bad_option",
            Self::NoSheet => "no_sheet",
            Self::NoHeader => "no_header",
            Self::BadName(_) => "bad_name",
            Self::BadValue { .. } => "bad_value",
            Self::Refused { .. } => "refused",
            #[cfg(feature = "template")]
            Self::BadTemplate(_) => "bad_template",
            Self::BadData { .. } => "bad_data",
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())?;
        match self {
            Self::Io(e) => write!(f, ": {e}"),
            Self::WrongKind(kind) => write!(f, ": {kind:?}"),
            Self::Damaged { part } if part.is_empty() => Ok(()),
            Self::Damaged { part: what }
            | Self::Refused { part: what }
            | Self::UnknownEncoding(what)
            | Self::BadName(what) => write!(f, ": {what}"),
            Self::BadOption(what) => write!(f, ": {what}"),
            #[cfg(feature = "template")]
            Self::BadTemplate(problem) => write!(f, ": {problem}"),
            Self::BadData { mark, rows } => {
                write!(f, ": {mark}")?;
                for (n, row) in rows.iter().enumerate() {
                    write!(f, "{} {row}", if n == 0 { " in row" } else { "," })?;
                }
                Ok(())
            }
            Self::TooLarge(limit) => write!(f, ": {}", limit.code()),
            Self::BadText { line } | Self::OpenQuote { line } => write!(f, ": line {line}"),
            Self::NoSheet | Self::NoHeader | Self::Password => Ok(()),
            Self::BadValue { row, column, wrong } => {
                write!(f, ": {} in row {row}, column {column}", wrong.code())
            }
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        if let Self::Io(e) = self {
            Some(e)
        } else {
            None
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}
