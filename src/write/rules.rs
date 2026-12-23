//! What may be typed into a column, and what stands out in it.

use std::borrow::Cow;
use std::io::Write;

use jiff::civil::Date;

use super::style::Looks;
use super::{Column, Style};
use crate::date;
use crate::error::Wrong;
use crate::functions;
use crate::number;
use crate::xml::escape;

/// What people may type into a column. Both bounds belong to what is allowed; without one there is none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Check {
    /// A whole number.
    Whole {
        /// The least.
        least: Option<i64>,
        /// The most.
        most: Option<i64>,
    },
    /// A number, with bounds as decimals are written.
    Number {
        /// The least.
        least: Option<String>,
        /// The most.
        most: Option<String>,
    },
    /// A day.
    Day {
        /// The first.
        first: Option<Date>,
        /// The last.
        last: Option<Date>,
    },
    /// A text of so many characters.
    Length {
        /// The least.
        least: u32,
        /// The most.
        most: u32,
    },
    /// What no other row has in this column.
    Unique,
    /// What makes a formula true. In it `{row}` is the row that is typed into: `C{row}>=B{row}`.
    Formula(String),
}

/// Which cells of a column stand out. It is looked at again whenever something changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum When {
    /// Numbers above this one.
    Above(String),
    /// Numbers below this one.
    Below(String),
    /// Exactly this text, whatever the case.
    Is(String),
    /// This text somewhere in it.
    Contains(String),
    /// Nothing in it.
    Empty,
    /// What stands in the column more than once.
    Twice,
    /// Where a formula is true. In it `{row}` is the row of the cell: `AND(C{row}<TODAY(),D{row}="open")`.
    Formula(String),
}

/// How a column is coloured by its numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Shade {
    Bars(u32),
    Between(u32, u32),
}

/// The most characters of a hint, and of a formula.
const HINT: usize = 255;
const FORMULA: usize = 8192;

/// A formula as a workbook keeps it, before XML.
pub(crate) fn kept(formula: &str) -> Result<Cow<'_, str>, Wrong> {
    let formula = formula.strip_prefix('=').unwrap_or(formula);
    if formula.is_empty() || (formula.len() > FORMULA && long(formula, FORMULA).is_err()) {
        return Err(Wrong::Long);
    }
    Ok(functions::kept(formula))
}

fn escaped(text: &str) -> String {
    let mut out = Vec::new();
    escape(text, &mut out);
    String::from_utf8(out).unwrap_or_default()
}

fn long(text: &str, most: usize) -> Result<(), Wrong> {
    if text.encode_utf16().count() > most {
        return Err(Wrong::Long);
    }
    Ok(())
}

/// A formula as it stands in a file, for the first of its rows.
fn formula(text: &str, row: u32) -> Result<String, Wrong> {
    let text = text.replace("{row}", &row.to_string());
    Ok(escaped(&kept(&text)?))
}

/// A text within a formula.
fn quoted(text: &str) -> Result<String, Wrong> {
    long(text, HINT)?;
    Ok(escaped(&format!("\"{}\"", text.replace('"', "\"\""))))
}

fn decimal(text: &str) -> Result<String, Wrong> {
    if number::is_decimal(text) {
        Ok(text.to_owned())
    } else {
        Err(Wrong::Number)
    }
}

/// The rule for typing into a column, `choices` being the place they stand in. Nothing where there is none.
pub(crate) fn validation(
    column: &Column,
    letters: &str,
    rows: (u32, u32),
    choices: Option<&str>,
    out: &mut Vec<u8>,
) -> Result<bool, Wrong> {
    let (first, last) = rows;
    if choices.is_none() && column.check.is_none() && column.help.is_none() {
        return Ok(false);
    }
    let bounds = |least: Option<String>, most: Option<String>| match (least, most) {
        (Some(a), Some(b)) => ("between", a, Some(b)),
        (Some(a), None) => ("greaterThanOrEqual", a, None),
        (None, Some(b)) => ("lessThanOrEqual", b, None),
        (None, None) => ("between", "-1E+300".to_owned(), Some("1E+300".to_owned())),
    };
    let serial = |day: Date| {
        date::number(day)
            .map(|n| n.to_string())
            .ok_or(Wrong::Number)
    };
    let (kind, (operator, one, two)) = match (&column.check, choices) {
        (_, Some(place)) => ("list", ("", place.to_owned(), None)),
        (None, None) => ("", ("", String::new(), None)),
        (Some(Check::Whole { least, most }), None) => {
            let text = |n: &Option<i64>| n.map(|n| n.to_string());
            ("whole", bounds(text(least), text(most)))
        }
        (Some(Check::Number { least, most }), None) => {
            let text = |n: &Option<String>| n.as_deref().map(decimal).transpose();
            ("decimal", bounds(text(least)?, text(most)?))
        }
        (Some(Check::Day { first, last }), None) => {
            let first = first.map(serial).transpose()?.or(Some("1".to_owned()));
            ("date", bounds(first, last.map(serial).transpose()?))
        }
        (Some(Check::Length { least, most }), None) => (
            "textLength",
            bounds(Some(least.to_string()), Some(most.to_string())),
        ),
        (Some(Check::Unique), None) => {
            let count = format!("COUNTIF({letters}${first}:{letters}${last},{letters}{first})=1");
            ("custom", ("", count, None))
        }
        (Some(Check::Formula(text)), None) => ("custom", ("", formula(text, first)?, None)),
    };
    // Writing into a Vec never fails.
    out.extend_from_slice(b"<dataValidation");
    for (name, value) in [("type", kind), ("operator", operator)] {
        if !value.is_empty() {
            let _ = write!(out, " {name}=\"{value}\"");
        }
    }
    out.extend_from_slice(b" allowBlank=\"1\"");
    if !kind.is_empty() {
        out.extend_from_slice(b" showErrorMessage=\"1\"");
    }
    if let Some(text) = &column.refusal {
        long(text, HINT - 30)?;
        let _ = write!(out, " error=\"{}\"", breaks(text));
    }
    if let Some(text) = &column.help {
        long(text, HINT)?;
        let _ = write!(out, " showInputMessage=\"1\" prompt=\"{}\"", breaks(text));
    }
    let _ = write!(out, " sqref=\"{letters}{first}:{letters}{last}\">");
    for (name, value) in [
        ("formula1", Some(one).filter(|o| !o.is_empty())),
        ("formula2", two),
    ] {
        if let Some(value) = value {
            let _ = write!(out, "<{name}>{value}</{name}>");
        }
    }
    out.extend_from_slice(b"</dataValidation>");
    Ok(true)
}

/// A line feed in an attribute would be read as a space.
fn breaks(text: &str) -> String {
    escaped(text).replace('\n', "&#10;")
}

/// Writes one conditional format; `at` counts them, the first being the strongest.
pub(crate) fn standing(
    when: &When,
    style: &Style,
    (left, right): (&str, &str),
    (first, last): (u32, u32),
    at: &mut u32,
    looks: &mut Looks,
    out: &mut Vec<u8>,
) -> Result<(), Wrong> {
    let cell = format!("{left}{first}");
    let (kind, more, text) = match when {
        When::Above(n) => ("cellIs", " operator=\"greaterThan\"".into(), decimal(n)?),
        When::Below(n) => ("cellIs", " operator=\"lessThan\"".into(), decimal(n)?),
        When::Is(text) => ("cellIs", " operator=\"equal\"".into(), quoted(text)?),
        When::Contains(text) => (
            "containsText",
            format!(" operator=\"containsText\" text=\"{}\"", escaped(text)),
            format!("NOT(ISERROR(SEARCH({},{cell})))", quoted(text)?),
        ),
        When::Empty => (
            "containsBlanks",
            String::new(),
            format!("LEN(TRIM({cell}))=0"),
        ),
        When::Twice => ("duplicateValues", String::new(), String::new()),
        When::Formula(text) => ("expression", String::new(), formula(text, first)?),
    };
    *at += 1;
    let look = looks.rule(style)?;
    let _ = write!(
        out,
        "<conditionalFormatting sqref=\"{left}{first}:{right}{last}\"><cfRule type=\"{kind}\" dxfId=\"{look}\" priority=\"{at}\"{more}>"
    );
    if !text.is_empty() {
        let _ = write!(out, "<formula>{text}</formula>");
    }
    out.extend_from_slice(b"</cfRule></conditionalFormatting>");
    Ok(())
}

pub(crate) fn shade(
    shade: Shade,
    letters: &str,
    (first, last): (u32, u32),
    at: &mut u32,
    out: &mut Vec<u8>,
) {
    *at += 1;
    let (kind, colors) = match shade {
        Shade::Bars(rgb) => ("dataBar", vec![rgb]),
        Shade::Between(low, high) => ("colorScale", vec![low, high]),
    };
    let colors: String = colors
        .iter()
        .map(|c| format!("<color rgb=\"FF{:06X}\"/>", c & 0xFF_FFFF))
        .collect();
    let _ = write!(
        out,
        "<conditionalFormatting sqref=\"{letters}{first}:{letters}{last}\"><cfRule type=\"{kind}\" priority=\"{at}\"><{kind}><cfvo type=\"min\"/><cfvo type=\"max\"/>{colors}</{kind}></cfRule></conditionalFormatting>"
    );
}
