//! What all sheets of a workbook share, whatever its format.

use super::{Line, Slot, Texts};
use crate::date::{self, Shows, When};
use crate::number;

/// What all sheets of a workbook share.
#[derive(Debug, Default)]
pub(crate) struct Shared {
    pub(super) texts: Texts,
    /// By the number a cell gives: its format.
    styles: Vec<Style>,
    formats: Vec<String>,
    /// Formats of the file by the number it gives them.
    own: std::collections::HashMap<u32, (u32, Shows)>,
    pub(super) from_1904: bool,
}

#[derive(Clone, Copy, Debug, Default)]
struct Style {
    shows: Shows,
    /// The number of a built-in format, or the place in `formats` behind [`OWN`].
    format: u32,
}

const OWN: u32 = 1 << 31;

impl Shared {
    /// A format the file writes down.
    pub(super) fn add_format(&mut self, id: u32, code: String) {
        let at = OWN + self.formats.len() as u32;
        self.own.insert(id, (at, date::shows(&code)));
        self.formats.push(code);
    }

    /// The next style, by the number of its format.
    pub(super) fn add_style(&mut self, format: u32) {
        let own = self.own.get(&format).copied();
        let (format, shows) = own.unwrap_or_else(|| (format, date::builtin(format).1));
        self.styles.push(Style { shows, format });
    }

    /// A number a workbook keeps in binary, as what its format shows.
    pub(super) fn slot(&self, value: f64, style: u32, line: &mut Line) -> Slot {
        let shows = self.shows(style);
        if shows != Shows::Number
            && let Some(slot) = date::when(value, shows, self.from_1904).map(slot_of)
        {
            return slot;
        }
        let from = line.text.len();
        if !value.is_finite() {
            line.text.push_str("#NUM!");
            let (a, b) = line.since(from);
            return Slot::Error(a, b);
        }
        number::from_float(value, &mut line.text);
        let (a, b) = line.since(from);
        Slot::Number(a, b)
    }

    pub(super) fn shows(&self, style: u32) -> Shows {
        self.styles
            .get(style as usize)
            .map_or(Shows::Number, |s| s.shows)
    }

    pub(super) fn format(&self, style: u32) -> &str {
        match self.styles.get(style as usize) {
            Some(s) if s.format >= OWN => self
                .formats
                .get((s.format - OWN) as usize)
                .map_or("", String::as_str),
            Some(s) => date::builtin(s.format).0,
            None => "",
        }
    }
}

pub(super) fn slot_of(when: When) -> Slot {
    match when {
        When::Day(day) => Slot::Date(day),
        When::Moment(at) => Slot::DateTime(at),
        When::Time(at) => Slot::Time(at),
        When::Lasting(long) => Slot::Duration(long),
    }
}
