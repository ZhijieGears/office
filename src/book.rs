//! What is changed in a workbook that is there already: its looks, its values, what it says of itself.

use std::collections::HashMap;
#[cfg(feature = "edit")]
use std::collections::hash_map::Entry;
use std::io::Write;

use crate::date::{self, Shows};
use crate::error::Wrong;
use crate::number;
#[cfg(feature = "edit")]
use crate::tree::Span;
use crate::tree::{Tree, What};
use crate::write::Value;
use crate::xml;

/// The looks a workbook has, to which others are added.
#[derive(Debug)]
pub(crate) struct Styles {
    tree: Tree,
    cells: u32,
    looks: Vec<u32>,
    /// How many of them were there before.
    old: usize,
    own: HashMap<u32, Shows>,
    added: HashMap<u32, u32>,
    #[cfg(feature = "edit")]
    more: More,
}

impl Styles {
    pub fn new(bytes: Vec<u8>) -> Option<Self> {
        let tree = Tree::own(bytes)?;
        let root = tree.root();
        let mut own = HashMap::new();
        #[cfg(feature = "edit")]
        let mut more = More::default();
        if let Some(formats) = tree.child(root, b"numFmts") {
            for format in tree.elements(formats) {
                let t = tree.tag(format);
                if let (Some(n), Some(code)) = (t.number(b"numFmtId"), t.text(b"formatCode")) {
                    own.insert(n, date::shows(&code));
                    #[cfg(feature = "edit")]
                    {
                        more.formats.entry(code).or_insert(n);
                        more.highest = more.highest.max(n);
                    }
                }
            }
        }
        let cells = tree.child(root, b"cellXfs")?;
        let looks: Vec<u32> = tree.elements(cells).collect();
        Some(Self {
            tree,
            cells,
            old: looks.len(),
            looks,
            own,
            added: HashMap::new(),
            #[cfg(feature = "edit")]
            more,
        })
    }

    fn format(&self, style: u32) -> u32 {
        let look = self.looks.get(style as usize);
        look.and_then(|l| self.tree.tag(*l).number(b"numFmtId"))
            .unwrap_or(0)
    }

    /// Puts a look behind the others and gives its number.
    fn push(&mut self, look: u32) -> u32 {
        self.tree.append(self.cells, look);
        self.looks.push(look);
        self.looks.len() as u32 - 1
    }

    /// The first of four looks like this one, that show a day, a day with a time, a time, and hours; none where it shows days itself.
    pub fn dated(&mut self, style: u32) -> Option<u32> {
        let format = self.format(style);
        let shows = self.own.get(&format).copied();
        let shows = shows.unwrap_or_else(|| date::builtin(format).1);
        if shows != Shows::Number {
            return None;
        }
        if let Some(first) = self.added.get(&style) {
            return Some(*first);
        }
        // A cell may name a look that is not there, whose number one of these would get.
        let old = self.looks.get(..self.old)?;
        let look = *old.get(style as usize)?;
        let first = self.looks.len() as u32;
        for format in ["14", "22", "21", "46"] {
            let new = self.tree.copy(look);
            self.tree.set(new, "numFmtId", format);
            self.tree.set(new, "applyNumberFormat", "1");
            self.push(new);
        }
        self.added.insert(style, first);
        Some(first)
    }

    pub fn changed(&self) -> bool {
        self.looks.len() > self.old
    }

    /// The part as it is with what was added.
    pub fn written(mut self) -> Vec<u8> {
        let count = self.looks.len().to_string();
        self.tree.set(self.cells, "count", &count);
        #[cfg(feature = "edit")]
        for list in std::mem::take(&mut self.more.lists).into_values() {
            self.tree.set(list.id, "count", &list.count.to_string());
        }
        self.tree.written()
    }

    /// The look for a value of a sort, `dated` being which of the four that show days and times.
    #[cfg(feature = "edit")]
    pub fn of_value(&mut self, style: u32, dated: Option<u32>) -> u32 {
        dated
            .and_then(|n| Some(self.dated(style)? + n))
            .unwrap_or(style)
    }
}

/// What a value is in a cell.
#[derive(Clone, Copy)]
pub(crate) enum Typed {
    Nothing,
    Number,
    Bool,
    /// Which of the four looks shows it.
    Dated(u32),
    Bad(Wrong),
}

/// Writes a value as a workbook keeps it; None where that is a text.
pub(crate) fn typed(value: &Value<'_>, from_1904: bool, out: &mut Vec<u8>) -> Option<Typed> {
    let day = |d| {
        date::number(d)
            .map(|n| if from_1904 { n - 1462 } else { n })
            .filter(|n| *n >= 0)
    };
    let part = |millis: i64| millis as f64 / 86_400_000.0;
    // Writing into a Vec never fails.
    let _ = match &value.bare() {
        Value::Picture(_) => return Some(Typed::Bad(Wrong::Picture)),
        Value::Empty
        | Value::Formula(..)
        | Value::Styled(..)
        | Value::Noted(..)
        | Value::Over(..) => return Some(Typed::Nothing),
        Value::Text(s) | Value::Link(s, _) => {
            out.extend_from_slice(s.as_bytes());
            return None;
        }
        Value::Number(s) => {
            if !number::is_decimal(s) {
                return Some(Typed::Bad(Wrong::Number));
            }
            out.extend_from_slice(s.as_bytes());
            return number::fits(s).then_some(Typed::Number);
        }
        Value::Int(n) => {
            number::int(*n, out);
            return number::fits_whole(*n).then_some(Typed::Number);
        }
        Value::Money(amount, currency) => {
            let Some(decimals) = number::decimals(currency) else {
                return Some(Typed::Bad(Wrong::Currency));
            };
            number::scaled(*amount, decimals, out);
            return number::fits_whole(*amount).then_some(Typed::Number);
        }
        Value::Bool(yes) => {
            out.push(if *yes { b'1' } else { b'0' });
            return Some(Typed::Bool);
        }
        Value::Date(d) => match day(*d) {
            Some(n) => {
                let _ = write!(out, "{n}");
                return Some(Typed::Dated(0));
            }
            None => write!(out, "{d}"),
        },
        Value::DateTime(at) => match day(at.date()) {
            Some(n) => {
                let _ = write!(out, "{}", n as f64 + part(date::millis(at.time())));
                return Some(Typed::Dated(1));
            }
            None => write!(out, "{at}"),
        },
        Value::Time(at) => {
            let _ = write!(out, "{}", part(date::millis(*at)));
            return Some(Typed::Dated(2));
        }
        Value::Duration(long) => {
            let _ = write!(out, "{}", part(long.as_millis() as i64));
            return Some(Typed::Dated(3));
        }
    };
    None
}

/// The order in which a workbook says how letters look.
#[cfg(feature = "edit")]
const FONT: [&[u8]; 15] = [
    b"b",
    b"i",
    b"strike",
    b"condense",
    b"extend",
    b"outline",
    b"shadow",
    b"u",
    b"vertAlign",
    b"sz",
    b"color",
    b"name",
    b"family",
    b"charset",
    b"scheme",
];

/// What is known of a workbook's looks to make others of them.
#[cfg(feature = "edit")]
#[derive(Debug, Default)]
struct More {
    /// Looks made of another and what is to be different.
    styled: HashMap<(u32, crate::Style), u32>,
    /// Fonts, fills, borders and formats, by the names of their lists.
    lists: HashMap<&'static str, List>,
    /// The formats there are, by what they say, and the highest number of one.
    formats: HashMap<String, u32>,
    highest: u32,
}

/// A list looks are put together from.
#[cfg(feature = "edit")]
#[derive(Debug)]
struct List {
    id: u32,
    old: Vec<u32>,
    count: u32,
    /// What has to stay behind all others; 0 if there is nothing.
    end: u32,
    /// What was put into it.
    new: HashMap<Vec<u8>, u32>,
}

/// More looks a workbook cannot have.
#[cfg(feature = "edit")]
const LOOKS: usize = 64_000;

#[cfg(feature = "edit")]
impl Styles {
    /// A look like another but for what `style` says.
    pub fn styled(&mut self, base: u32, style: &crate::Style) -> Option<u32> {
        let key = (base, style.clone());
        if let Some(n) = self.more.styled.get(&key) {
            return Some(*n);
        }
        if self.looks.len() >= LOOKS {
            return None;
        }
        let look = *self.looks.get(base as usize)?;
        let root = self.tree.root();
        let prefix = {
            let name = self.tree.tag(root).name();
            let name = name.strip_suffix(b"styleSheet").unwrap_or_default();
            String::from_utf8_lossy(name).into_owned()
        };
        let mut says: Vec<(&str, &str, u32)> = Vec::new();
        let color = |rgb: u32| format!("rgb=\"FF{:06X}\"", rgb & 0xFF_FFFF);
        let letters = style.bold || style.italic || style.strike || style.underline;
        if letters || style.size.is_some() || style.color.is_some() {
            let before = self.tree.tag(look).number(b"fontId").unwrap_or(0) as usize;
            let font = self.list("fonts")?.old.get(before).copied();
            let mut parts: Vec<(usize, Vec<u8>)> = Vec::new();
            for kid in font.into_iter().flat_map(|f| self.tree.elements(f)) {
                let at = FONT.iter().position(|n| *n == self.tree.local(kid));
                let mut bytes = Vec::new();
                self.tree.write(kid, &mut bytes);
                parts.push((at.unwrap_or(FONT.len()), bytes));
            }
            let mut put = |name: &[u8], more: String| {
                let at = FONT.iter().position(|n| *n == name).unwrap_or(0);
                parts.retain(|(n, _)| *n != at);
                let name = String::from_utf8_lossy(name);
                parts.push((at, format!("<{prefix}{name}{more}/>").into_bytes()));
            };
            for (yes, name) in [
                (style.bold, &b"b"[..]),
                (style.italic, b"i"),
                (style.strike, b"strike"),
                (style.underline, b"u"),
            ] {
                if yes {
                    put(name, String::new());
                }
            }
            if let Some(size) = style.size {
                put(b"sz", format!(" val=\"{size}\""));
            }
            if let Some(rgb) = style.color {
                put(b"color", format!(" {}", color(rgb)));
            }
            parts.sort_by_key(|(at, _)| *at);
            let inside: Vec<u8> = parts.into_iter().flat_map(|(_, b)| b).collect();
            let n = self.listed("fonts", &format!("{prefix}font"), &inside)?;
            says.push(("fontId", "applyFont", n));
        }
        if let Some(rgb) = style.fill {
            let inside = format!(
                "<{prefix}patternFill patternType=\"solid\"><{prefix}fgColor {}/><{prefix}bgColor indexed=\"64\"/></{prefix}patternFill>",
                color(rgb)
            );
            let n = self.listed("fills", &format!("{prefix}fill"), inside.as_bytes())?;
            says.push(("fillId", "applyFill", n));
        }
        if let Some(lines) = style.border {
            let around = lines == crate::Border::Around;
            let side = |name: &str, line: bool| {
                if line {
                    format!(
                        "<{prefix}{name} style=\"thin\"><{prefix}color auto=\"1\"/></{prefix}{name}>"
                    )
                } else {
                    format!("<{prefix}{name}/>")
                }
            };
            let inside = [
                side("left", around),
                side("right", around),
                side("top", true),
                side("bottom", around),
                side("diagonal", false),
            ]
            .concat();
            let n = self.listed("borders", &format!("{prefix}border"), inside.as_bytes())?;
            says.push(("borderId", "applyBorder", n));
        }
        if let Some(format) = &style.format {
            let n = self.numbered(root, &prefix, format)?;
            says.push(("numFmtId", "applyNumberFormat", n));
        }
        let new = self.tree.copy(look);
        for (name, applies, n) in says {
            self.tree.set(new, name, &n.to_string());
            self.tree.set(new, applies, "1");
        }
        if style.align.is_some() || style.wrap || style.middle {
            self.aligned(new, &prefix, style);
        }
        let n = self.push(new);
        self.more.styled.insert(key, n);
        Some(n)
    }

    fn list(&mut self, name: &'static str) -> Option<&mut List> {
        let place = match self.more.lists.entry(name) {
            Entry::Occupied(known) => return Some(known.into_mut()),
            Entry::Vacant(place) => place,
        };
        let id = self.tree.child(self.tree.root(), name.as_bytes())?;
        let end = self.tree.child(id, b"extLst").unwrap_or(0);
        let old: Vec<u32> = self.tree.elements(id).filter(|k| *k != end).collect();
        Some(place.insert(List {
            id,
            count: old.len() as u32,
            old,
            end,
            new: HashMap::new(),
        }))
    }

    /// Puts something into a list, once for all that is the same, and gives its number in it.
    fn listed(&mut self, list: &'static str, name: &str, inside: &[u8]) -> Option<u32> {
        let list = self.list(list)?;
        if let Some(n) = list.new.get(inside) {
            return Some(*n);
        }
        let n = list.count;
        list.count += 1;
        list.new.insert(inside.to_vec(), n);
        let (id, end) = (list.id, list.end);
        let begin = format!("<{name}>");
        let bytes = [begin.as_bytes(), inside, b"</", name.as_bytes(), b">"].concat();
        self.tree.insert(id, &bytes, end);
        Some(n)
    }

    /// The number of a format, of a new one if it is not there.
    fn numbered(&mut self, root: u32, prefix: &str, format: &str) -> Option<u32> {
        if format == "@" {
            return Some(49);
        }
        if let Some(n) = self.more.formats.get(format) {
            return Some(*n);
        }
        if self.tree.child(root, b"numFmts").is_none() {
            let open = format!("<{prefix}numFmts count=\"0\">");
            let open = self.tree.add(open.as_bytes());
            let close = self.tree.add(format!("</{prefix}numFmts>").as_bytes());
            let new = self.tree.node(root, What::Element(open, close));
            let first = self.tree.elements(root).next().unwrap_or(0);
            self.tree.put(root, new, first);
        }
        // Smaller ones are those every workbook has.
        let n = self.more.highest.max(163) + 1;
        let mut line = format!("<{prefix}numFmt numFmtId=\"{n}\" formatCode=\"").into_bytes();
        xml::escape(format, &mut line);
        line.extend_from_slice(b"\"/>");
        let list = self.list("numFmts")?;
        list.count += 1;
        let (id, end) = (list.id, list.end);
        self.tree.insert(id, &line, end);
        self.own.insert(n, date::shows(format));
        self.more.formats.insert(format.to_owned(), n);
        self.more.highest = n;
        Some(n)
    }

    fn aligned(&mut self, look: u32, prefix: &str, style: &crate::Style) {
        self.tree.set(look, "applyAlignment", "1");
        let id = self.tree.child(look, b"alignment").unwrap_or_else(|| {
            // Makes room, if there was nothing in it.
            let nothing = self.tree.insert(look, b"", 0);
            self.tree.remove(nothing);
            let span = self.tree.add(format!("<{prefix}alignment/>").as_bytes());
            let new = self.tree.node(look, What::Element(span, Span::default()));
            let first = self.tree.kids(look).next().unwrap_or(0);
            self.tree.put(look, new, first);
            new
        });
        if let Some(align) = style.align {
            let to = match align {
                crate::Align::Left => "left",
                crate::Align::Center => "center",
                crate::Align::Right => "right",
            };
            self.tree.set(id, "horizontal", to);
        }
        if style.middle {
            self.tree.set(id, "vertical", "center");
        }
        if style.wrap {
            self.tree.set(id, "wrapText", "1");
        }
    }
}

/// Says in a workbook that its formulas are to be reckoned when it is opened.
pub(crate) fn reckon(tree: &mut Tree) {
    let root = tree.root();
    if let Some(id) = tree.child(root, b"calcPr") {
        tree.set(id, "fullCalcOnLoad", "1");
        return;
    }
    let name = tree.tag(root).name().to_vec();
    let prefix = name.strip_suffix(b"workbook").unwrap_or_default().to_vec();
    let span = tree.add(&[b"<", prefix.as_slice(), b"calcPr fullCalcOnLoad=\"1\"/>"].concat());
    let new = tree.node(root, What::Bytes(span));
    let behind = |k: &u32| {
        matches!(
            tree.local(*k),
            b"oleSize"
                | b"customWorkbookViews"
                | b"pivotCaches"
                | b"smartTagPr"
                | b"smartTagTypes"
                | b"webPublishing"
                | b"fileRecoveryPr"
                | b"webPublishObjects"
                | b"extLst"
        )
    };
    let next = tree.elements(root).find(behind);
    tree.put(root, new, next.unwrap_or(0));
}

/// The sheets of a workbook with the number of their relation, and whether it counts from 1904.
pub(crate) fn names(tree: &Tree) -> Option<(Vec<(String, String)>, bool)> {
    let root = tree.root();
    let mut sheets = Vec::new();
    for sheet in tree
        .child(root, b"sheets")
        .into_iter()
        .flat_map(|all| tree.elements(all))
    {
        let tag = tree.tag(sheet);
        sheets.push((tag.text(b"name")?, tag.text(b"id")?));
    }
    let props = tree.child(root, b"workbookPr");
    let from_1904 = props.is_some_and(|p| tree.tag(p).yes(b"date1904", false));
    Some((sheets, from_1904))
}
