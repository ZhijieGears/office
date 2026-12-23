#![cfg_attr(
    all(
        feature = "document",
        feature = "edit",
        feature = "formats",
        feature = "password",
        feature = "template"
    ),
    doc = include_str!("../README.md")
)]
#![cfg_attr(
    not(all(
        feature = "document",
        feature = "edit",
        feature = "formats",
        feature = "password",
        feature = "template"
    )),
    doc = "Excel, CSV, Word and PowerPoint files. The whole page needs all features.",
    allow(
        dead_code,
        unused_imports,
        reason = "what features share is there with each of them; with all, everything has to be used"
    )
)]

#[cfg(feature = "edit")]
mod areas;
#[cfg(any(feature = "edit", feature = "template"))]
mod book;
mod compound;
mod date;
#[cfg(feature = "document")]
pub mod document;
#[cfg(feature = "edit")]
mod edit;
mod error;
#[cfg(feature = "template")]
mod fill;
mod formula;
mod functions;
mod kind;
mod number;
mod package;
#[cfg(feature = "password")]
mod password;
mod picture;
mod read;
mod scan;
mod tree;
mod write;
mod xml;
mod zip;

#[cfg(feature = "edit")]
pub use edit::Edit;
pub use error::{Error, Limit, Wrong};
#[cfg(feature = "template")]
pub use fill::{
    Asked, Data, Fault, Field, Fields, List, Part, Place, Problem, Record, Sort, Template,
    TemplateOptions, Words,
};
pub use kind::{Kind, kind};
#[cfg(feature = "password")]
pub use password::{lock, unlock};
pub use read::{
    Cell, Csv, Habits, Header, Limits, Merged, Order, Pick, Picture, ReadOptions, Reader, Row,
    Seen, Sheet, Source,
};
pub use write::{
    Align, Border, Chart, ChartKind, Check, Column, CsvOptions, Paper, Print, RowOptions,
    SheetOptions, Style, Total, Value, When, WorkbookOptions, Writer,
};
