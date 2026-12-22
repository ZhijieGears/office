#![doc = include_str!("../README.md")]

mod date;
mod error;
mod fill;
mod kind;
mod number;
mod package;
mod read;
mod scan;
mod write;
mod xml;
mod zip;

pub use error::{Error, Limit, Wrong};
pub use fill::{
    Asked, Data, Fault, Field, Fields, List, Part, Place, Problem, Record, Sort, Template,
    TemplateOptions, Words,
};
pub use kind::{Kind, kind};
pub use read::{Cell, Csv, Header, Limits, Merged, Pick, ReadOptions, Reader, Row, Sheet, Source};
pub use write::{Column, CsvOptions, Value, WorkbookOptions, Writer};
