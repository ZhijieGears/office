#![doc = include_str!("../README.md")]

mod date;
mod error;
mod fill;
mod formula;
mod kind;
mod number;
mod package;
mod picture;
mod read;
mod scan;
mod tree;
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
pub use write::{
    Align, Border, Chart, ChartKind, Check, Column, CsvOptions, Paper, Print, RowOptions,
    SheetOptions, Style, Total, Value, When, WorkbookOptions, Writer,
};
