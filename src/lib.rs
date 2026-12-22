#![doc = include_str!("../README.md")]

mod date;
mod error;
mod kind;
mod number;
mod package;
mod read;
mod scan;
mod write;
mod xml;
mod zip;

pub use error::{Error, Limit, Wrong};
pub use kind::{Kind, kind};
pub use read::{Cell, Csv, Header, Limits, Merged, Pick, ReadOptions, Reader, Row, Sheet, Source};
pub use write::{Column, CsvOptions, Value, WorkbookOptions, Writer};
