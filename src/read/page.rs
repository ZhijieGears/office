//! Tables that call themselves `.xls` and are web pages, or the XML of Excel 2003. They are held in memory.

use std::io::{Read, Seek, SeekFrom};

use super::xlsb::text_slot;
use super::{Common, Line, Merged, Pick, ReadOptions, Sheet, Slot, detect};
use crate::error::{Error, Limit};
use crate::kind::Kind;
use crate::number;
use crate::tree::{Piece, Walk, tag};
use crate::xml::{self, Tag};

#[derive(Debug)]
pub(crate) struct Page<R> {
    file: R,
    pub(super) common: Common,
    sheets: Vec<Vec<Row>>,
    merged: Vec<Vec<Merged>>,
    next: usize,
}

#[derive(Debug, Default)]
struct Row {
    /// From 0.
    number: u32,
    hidden: bool,
    cells: Vec<(u32, Held)>,
}

#[derive(Debug)]
enum Held {
    Text(String),
    Number(String),
    Error(String),
    Bool(bool),
    When(String),
}

/// What is put together while a table is read.
struct Making {
    sheets: Vec<Vec<Row>>,
    merged: Vec<Vec<Merged>>,
    /// By column: the row behind the last that a cell above reaches into.
    covered: Vec<u32>,
    row: u32,
    column: u32,
    most_columns: u32,
    left: u64,
}

impl Making {
    fn sheet(&mut self) {
        self.sheets.push(Vec::new());
        self.merged.push(Vec::new());
        self.covered.clear();
        (self.row, self.column) = (0, 0);
    }

    fn row(&mut self, hidden: bool) -> Result<(), Error> {
        self.left = self
            .left
            .checked_sub(1)
            .ok_or(Error::TooLarge(Limit::Rows))?;
        let number = self.row;
        if let Some(sheet) = self.sheets.last_mut() {
            sheet.push(Row {
                number,
                hidden,
                cells: Vec::new(),
            });
        }
        self.column = 0;
        Ok(())
    }

    /// Puts a cell into the next place that no cell from above reaches into, and says how far it goes itself.
    fn cell(&mut self, held: Option<Held>, wide: u32, high: u32) -> Result<(), Error> {
        while self
            .covered
            .get(self.column as usize)
            .is_some_and(|to| *to > self.row)
        {
            self.column += 1;
        }
        let (wide, high) = (wide.clamp(1, 16_384), high.clamp(1, 1 << 20));
        let last = self.column + wide;
        if last > self.most_columns {
            return Err(Error::TooLarge(Limit::Columns));
        }
        if high > 1 {
            if self.covered.len() < last as usize {
                self.covered.resize(last as usize, 0);
            }
            for to in self
                .covered
                .iter_mut()
                .take(last as usize)
                .skip(self.column as usize)
            {
                *to = self.row + high;
            }
        }
        if let Some(merged) = self.merged.last_mut().filter(|_| wide > 1 || high > 1) {
            merged.push(Merged {
                rows: (self.row + 1, self.row + high),
                columns: (self.column, last - 1),
            });
        }
        if let (Some(held), Some(row)) = (held, self.sheets.last_mut().and_then(|s| s.last_mut())) {
            row.cells.push((self.column, held));
        }
        self.column = last;
        Ok(())
    }
}

impl<R: Read + Seek> Page<R> {
    pub fn open(mut file: R, kind: Kind, options: &ReadOptions) -> Result<Self, Error> {
        let limits = &options.limits;
        file.seek(SeekFrom::Start(0))?;
        let csv = &options.csv;
        let mut said = csv.encoding.clone();
        let (encoding, start) =
            detect::encoding(&mut file, said.as_deref(), csv.country.as_deref())?;
        file.seek(SeekFrom::Start(start))?;
        let most = limits.unpacked.min(limits.texts as u64);
        let mut raw = Vec::new();
        file.by_ref().take(most + 1).read_to_end(&mut raw)?;
        if raw.len() as u64 > most {
            return Err(Error::TooLarge(Limit::Unpacked));
        }
        // A page names its encoding itself, unless its first bytes do.
        if said.is_none() && start == 0 && !encoding.name().starts_with("UTF-16") {
            let head = String::from_utf8_lossy(raw.get(..raw.len().min(2048)).unwrap_or_default())
                .to_lowercase();
            said = ["charset=", "encoding="]
                .iter()
                .find_map(|w| Some(head.split_once(w)?.1))
                .map(|r| r.trim_start_matches(['"', '\'']))
                .map(|r| {
                    r.chars()
                        .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
                        .collect()
                });
        }
        let named = said.and_then(|s| encoding_rs::Encoding::for_label(s.as_bytes()));
        let utf8 = std::str::from_utf8(&raw).is_ok();
        let encoding = named.filter(|_| !utf8).unwrap_or(encoding);
        let text = encoding.decode_without_bom_handling(&raw).0.into_owned();
        let mut making = Making {
            sheets: Vec::new(),
            merged: Vec::new(),
            covered: Vec::new(),
            row: 0,
            column: 0,
            most_columns: u32::try_from(limits.columns.min(16_384)).unwrap_or(16_384),
            // The header, and rows with nothing in them.
            left: limits.rows.saturating_mul(2).saturating_add(1000),
        };
        let mut common = Common {
            kind,
            ..Common::default()
        };
        if kind == Kind::Html {
            html(&text, &mut making)?;
            for n in 1..=making.sheets.len() {
                let name = format!("Table {n}");
                common.sheets.push(Sheet {
                    name,
                    hidden: false,
                });
            }
        } else {
            common.sheets = xml_of_2003(&text, &mut making)?;
        }
        let mut page = Self {
            file,
            common,
            sheets: making.sheets,
            merged: making.merged,
            next: 0,
        };
        page.go(&options.sheet)?;
        Ok(page)
    }

    pub fn go(&mut self, pick: &Pick) -> Result<(), Error> {
        let at = self.common.find(pick)?;
        self.common.open(at);
        let merged = self.merged.get(at);
        self.common.merged = merged.cloned().unwrap_or_default();
        self.next = 0;
        Ok(())
    }

    pub fn next(&mut self, line: &mut Line) -> Result<bool, Error> {
        line.clear();
        let row = self
            .sheets
            .get(self.common.current)
            .and_then(|s| s.get(self.next));
        let Some(row) = row else {
            return Ok(false);
        };
        self.next += 1;
        line.is(row.number, row.hidden);
        for (column, held) in &row.cells {
            let from = line.text.len();
            let slot = match held {
                Held::Text(text) => text_slot(line, text, false),
                Held::Error(text) => text_slot(line, text, true),
                Held::Bool(yes) => Slot::Bool(*yes),
                Held::When(text) => super::book::iso(text, line, from),
                Held::Number(text) => {
                    if number::plain(text, &mut line.text) {
                        let (a, b) = line.since(from);
                        Slot::Number(a, b)
                    } else {
                        text_slot(line, text, false)
                    }
                }
            };
            line.put(*column as usize, slot, 0);
        }
        Ok(true)
    }

    pub fn into_file(self) -> R {
        self.file
    }
}

/// The workbook of Excel 2003 in XML: no archive, one element for everything. What is said counts only at its own depth: a note in a cell has
/// a `Data` too, and what pivot tables keep has rows.
fn xml_of_2003(text: &str, making: &mut Making) -> Result<Vec<Sheet>, Error> {
    let broken = || Error::damaged("");
    let bytes = text.as_bytes();
    let mut names = Vec::new();
    let mut walk = Walk::default();
    let mut kind: Option<Vec<u8>> = None;
    let mut words = String::new();
    let (mut wide, mut high) = (1, 1);
    let mut held = None;
    let mut within = 0_usize;
    loop {
        match walk.next(bytes).ok_or_else(broken)? {
            Piece::Tag(span) => {
                let tag = tag(bytes, span);
                if tag.closes() {
                    within = within.checked_sub(1).ok_or_else(broken)?;
                }
                let deep = within;
                within += usize::from(!tag.closes() && !tag.empty());
                match (deep, tag.local(), tag.closes()) {
                    (1, b"Worksheet", false) => {
                        let name = tag.text(b"Name").unwrap_or_default();
                        names.push(Sheet {
                            name,
                            hidden: false,
                        });
                        making.sheet();
                    }
                    (3, b"Visible", false) if !tag.empty() => {
                        kind = Some(Vec::new());
                        words.clear();
                    }
                    (3, b"Visible", true) => {
                        kind = None;
                        if let Some(sheet) = names.last_mut() {
                            sheet.hidden =
                                matches!(words.trim(), "SheetHidden" | "SheetVeryHidden");
                        }
                    }
                    (3, b"Row", false) => {
                        if let Some(n) = tag.number(b"Index") {
                            making.row = n.clamp(1, 1 << 20) - 1;
                        }
                        making.row(tag.yes(b"Hidden", false))?;
                        if tag.empty() {
                            making.row += 1;
                        }
                    }
                    (3, b"Row", true) => making.row += 1,
                    (4, b"Cell", false) => {
                        if let Some(n) = tag.number(b"Index") {
                            making.column = n.clamp(1, 16_384) - 1;
                        }
                        let more = |name| tag.number(name).unwrap_or(0).min(1 << 20) + 1;
                        (wide, high) = (more(b"MergeAcross"), more(b"MergeDown"));
                        held = None;
                        if tag.empty() {
                            making.cell(None, wide, high)?;
                        }
                    }
                    (4, b"Cell", true) => making.cell(held.take(), wide, high)?,
                    (5, b"Data", false) if !tag.empty() => {
                        kind = Some(tag.get(b"Type").unwrap_or_default().to_vec());
                        words.clear();
                    }
                    (5, b"Data", true) => {
                        let text = std::mem::take(&mut words);
                        held = match kind.take().as_deref() {
                            _ if text.is_empty() => None,
                            Some(b"Number") => Some(Held::Number(text)),
                            Some(b"Boolean") => Some(Held::Bool(text.trim() == "1")),
                            Some(b"DateTime") => {
                                // 2026-12-31T00:00:00.000 is a day.
                                let day = text.strip_suffix("T00:00:00.000").map(str::to_owned);
                                Some(Held::When(day.unwrap_or(text)))
                            }
                            Some(b"Error") => Some(Held::Error(text)),
                            _ => Some(Held::Text(text)),
                        };
                    }
                    _ => {}
                }
            }
            Piece::Text(span) if kind.is_some() => {
                if !xml::unescape(span.of(bytes), &mut words) {
                    return Err(broken());
                }
            }
            Piece::Raw(span) if kind.is_some() => {
                words.push_str(&String::from_utf8_lossy(span.of(bytes)));
            }
            Piece::Text(_) | Piece::Raw(_) | Piece::Other(_) => {}
            Piece::End if within == 0 => return Ok(names),
            Piece::End => return Err(broken()),
        }
    }
}

/// The tables of a web page, as forgiving as browsers are: ends of rows and cells may be missing. A table within a cell is part of its text.
fn html(text: &str, making: &mut Making) -> Result<(), Error> {
    let mut rest = text;
    let mut deep = 0;
    let mut open: Option<(u32, u32, Option<String>)> = None;
    let mut words = String::new();
    let mut in_row = false;
    let end =
        |making: &mut Making, open: &mut Option<(u32, u32, Option<String>)>, words: &mut String| {
            let Some((wide, high, number)) = open.take() else {
                return Ok(());
            };
            let text = std::mem::take(words);
            let text = text.lines().map(str::trim).collect::<Vec<_>>().join("\n");
            let text = text.trim();
            // Excel writes the number behind what is shown into an attribute of its own.
            let held = number.filter(|n| !n.is_empty()).map(Held::Number);
            let held = held.or((!text.is_empty()).then(|| Held::Text(text.to_owned())));
            making.cell(held, wide, high)
        };
    while let Some(at) = rest.find('<') {
        let (before, tag) = rest.split_at(at);
        if open.is_some() {
            shown(before, &mut words);
        }
        if tag.starts_with("<!--") {
            rest = tag.split_once("-->").map_or("", |(_, r)| r);
            continue;
        }
        let Some(to) = xml::tag_end(tag.as_bytes(), &mut 1, &mut 0) else {
            break;
        };
        let inside = Tag(tag.as_bytes().get(1..to).unwrap_or_default());
        rest = tag.get(to + 1..).unwrap_or_default();
        let name = inside.local().to_ascii_lowercase();
        let closes = inside.closes();
        let attribute = |name: &str| {
            let found = Loose(inside.0).find(|(n, _)| n.eq_ignore_ascii_case(name.as_bytes()));
            found.map(|(_, v)| String::from_utf8_lossy(v).trim().to_owned())
        };
        match (name.as_slice(), closes) {
            (b"script" | b"style" | b"title", false) => {
                rest = behind(rest, &name);
            }
            (b"table", false) => {
                deep += 1;
                if deep == 1 {
                    making.sheet();
                }
            }
            (b"table", true) if deep > 0 => {
                deep -= 1;
                if deep == 0 {
                    end(making, &mut open, &mut words)?;
                    in_row = false;
                }
            }
            (b"tr", closes) if deep == 1 => {
                end(making, &mut open, &mut words)?;
                if in_row {
                    making.row += 1;
                }
                in_row = !closes;
                if !closes {
                    let hidden = attribute("style")
                        .is_some_and(|s| s.replace(' ', "").contains("display:none"));
                    making.row(hidden)?;
                }
            }
            (b"td" | b"th", false) if deep == 1 => {
                end(making, &mut open, &mut words)?;
                if !in_row {
                    making.row(false)?;
                    in_row = true;
                }
                let span = |name| attribute(name).and_then(|v| v.parse().ok()).unwrap_or(1);
                open = Some((span("colspan"), span("rowspan"), attribute("x:num")));
            }
            (b"td" | b"th", true) if deep == 1 => end(making, &mut open, &mut words)?,
            (b"br" | b"p" | b"div" | b"li" | b"tr", _) => words.push('\n'),
            (b"td" | b"th", _) => words.push(' '),
            _ => {}
        }
    }
    end(making, &mut open, &mut words)
}

/// From the end tag of this name on; nothing where there is none.
fn behind<'t>(text: &'t str, name: &[u8]) -> &'t str {
    let ends = |at: &usize| {
        let there = text.as_bytes().get(at + 2..at + 2 + name.len());
        there.is_some_and(|t| t.eq_ignore_ascii_case(name))
    };
    let mut all = text.match_indices("</").map(|(at, _)| at);
    all.find(ends)
        .and_then(|at| text.get(at..))
        .unwrap_or_default()
}

/// Attributes as web pages have them, with quotes or without, or without a value.
struct Loose<'a>(&'a [u8]);

impl<'a> Iterator for Loose<'a> {
    type Item = (&'a [u8], &'a [u8]);

    fn next(&mut self) -> Option<Self::Item> {
        let space = |b: &u8| b.is_ascii_whitespace();
        // The name of the tag, or what is left of the attribute before.
        let from = self.0.iter().position(space)?;
        let rest = self.0.get(from..)?.trim_ascii_start();
        let end = rest
            .iter()
            .position(|b| space(b) || *b == b'=')
            .unwrap_or(rest.len());
        let (name, behind) = rest.split_at_checked(end)?;
        if name.is_empty() {
            return None;
        }
        let Some(value) = behind.trim_ascii_start().strip_prefix(b"=") else {
            self.0 = behind;
            return Some((name, b""));
        };
        let value = value.trim_ascii_start();
        let (value, behind) = match value.first() {
            Some(quote @ (b'"' | b'\'')) => {
                let inside = value.get(1..)?;
                let end = inside
                    .iter()
                    .position(|b| b == quote)
                    .unwrap_or(inside.len());
                inside.split_at_checked(end)?
            }
            _ => value.split_at_checked(value.iter().position(space).unwrap_or(value.len()))?,
        };
        self.0 = behind;
        Some((name, value))
    }
}

/// What a browser shows of a text: runs of space as one, entities as what they stand for.
fn shown(text: &str, out: &mut String) {
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if c.is_ascii_whitespace() {
            rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace());
            if !out.is_empty() && !out.ends_with([' ', '\n']) {
                out.push(' ');
            }
            continue;
        }
        if c == '&'
            && let Some(end) = rest.bytes().take(12).position(|b| b == b';')
            && let Some(c) = rest.get(1..end).and_then(entity)
        {
            out.push(c);
            rest = rest.get(end + 1..).unwrap_or_default();
            continue;
        }
        out.push(c);
        rest = rest.get(c.len_utf8()..).unwrap_or_default();
    }
}

/// The entities that programs write into tables; one that is not known stays as it stands.
fn entity(name: &str) -> Option<char> {
    if let Some(n) = name.strip_prefix('#') {
        let hex = n.strip_prefix(['x', 'X']);
        let n = hex.map_or_else(|| n.parse().ok(), |x| u32::from_str_radix(x, 16).ok())?;
        return char::from_u32(n).map(|c| if c == '\u{A0}' { ' ' } else { c });
    }
    const LATIN: [&str; 96] = [
        "nbsp", "iexcl", "cent", "pound", "curren", "yen", "brvbar", "sect", "uml", "copy", "ordf",
        "laquo", "not", "shy", "reg", "macr", "deg", "plusmn", "sup2", "sup3", "acute", "micro",
        "para", "middot", "cedil", "sup1", "ordm", "raquo", "frac14", "frac12", "frac34", "iquest",
        "Agrave", "Aacute", "Acirc", "Atilde", "Auml", "Aring", "AElig", "Ccedil", "Egrave",
        "Eacute", "Ecirc", "Euml", "Igrave", "Iacute", "Icirc", "Iuml", "ETH", "Ntilde", "Ograve",
        "Oacute", "Ocirc", "Otilde", "Ouml", "times", "Oslash", "Ugrave", "Uacute", "Ucirc",
        "Uuml", "Yacute", "THORN", "szlig", "agrave", "aacute", "acirc", "atilde", "auml", "aring",
        "aelig", "ccedil", "egrave", "eacute", "ecirc", "euml", "igrave", "iacute", "icirc",
        "iuml", "eth", "ntilde", "ograve", "oacute", "ocirc", "otilde", "ouml", "divide", "oslash",
        "ugrave", "uacute", "ucirc", "uuml", "yacute", "thorn", "yuml",
    ];
    match name {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        "nbsp" => Some(' '),
        "euro" => Some('€'),
        "ndash" => Some('–'),
        "mdash" => Some('—'),
        "lsquo" => Some('‘'),
        "rsquo" => Some('’'),
        "ldquo" => Some('“'),
        "rdquo" => Some('”'),
        "bull" => Some('•'),
        "hellip" => Some('…'),
        "trade" => Some('™'),
        _ => {
            let n = LATIN.iter().position(|l| *l == name)?;
            char::from_u32(0xA0 + n as u32)
        }
    }
}
