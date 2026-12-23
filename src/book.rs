//! What is changed in a workbook that is there already: its looks, its values, what it says of itself.

use std::collections::HashMap;
use std::io::Write;

use crate::date::{self, Shows};
use crate::error::Wrong;
use crate::number;
use crate::tree::{Tree, What};
use crate::write::Value;
use crate::xml;

/// The looks a workbook has, to which others are added.
#[derive(Debug)]
pub(crate) struct Styles {
    pub tree: Tree,
    cells: u32,
    looks: Vec<u32>,
    own: HashMap<u32, Shows>,
    added: HashMap<u32, u32>,
    /// Looks made of another and what is to be different.
    #[cfg(feature = "edit")]
    styled: HashMap<(u32, crate::Style), u32>,
    /// How much was put behind the elements of each list.
    #[cfg(feature = "edit")]
    lists: HashMap<u32, u32>,
    #[cfg(feature = "edit")]
    next_format: Option<u32>,
}

impl Styles {
    pub fn new(bytes: Vec<u8>) -> Option<Self> {
        let tree = Tree::parse(bytes)?;
        let root = tree.root();
        let own = tree
            .child(root, b"numFmts")
            .map(|all| {
                tree.elements(all)
                    .filter_map(|f| {
                        let t = tree.tag(f);
                        Some((t.number(b"numFmtId")?, date::shows(&t.text(b"formatCode")?)))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let cells = tree.child(root, b"cellXfs")?;
        let looks = tree.elements(cells).collect();
        Some(Self {
            tree,
            cells,
            looks,
            own,
            added: HashMap::new(),
            #[cfg(feature = "edit")]
            styled: HashMap::new(),
            #[cfg(feature = "edit")]
            lists: HashMap::new(),
            #[cfg(feature = "edit")]
            next_format: None,
        })
    }

    fn format(&self, style: u32) -> u32 {
        let look = self.looks.get(style as usize);
        look.and_then(|l| self.tree.tag(*l).number(b"numFmtId"))
            .unwrap_or(0)
    }

    /// The first of four looks like this one, that show a day, a day with a time, a time, and hours; none where it shows days itself.
    pub fn dated(&mut self, style: u32) -> Option<u32> {
        let format = self.format(style);
        let shows = self
            .own
            .get(&format)
            .copied()
            .unwrap_or_else(|| date::builtin(format).1);
        if shows != Shows::Number {
            return None;
        }
        if let Some(first) = self.added.get(&style) {
            return Some(*first);
        }
        let look = *self.looks.get(style as usize)?;
        let first = self.looks.len() as u32;
        for format in ["14", "22", "21", "46"] {
            let What::Element(open, close) = self.tree.what(look) else {
                return None;
            };
            let kids = self.tree.kids(look).to_vec();
            let new = self
                .tree
                .node(self.cells, What::Element(open, close), Vec::new());
            // The same kids stand below both.
            if let Some(node) = self.tree.nodes.get_mut(new as usize) {
                node.kids = kids;
            }
            self.tree.set(new, "numFmtId", format);
            self.tree.set(new, "applyNumberFormat", "1");
            if let Some(cells) = self.tree.nodes.get_mut(self.cells as usize) {
                cells.kids.push(new);
            }
            self.looks.push(new);
        }
        self.tree.set(self.cells, "count", &(first + 4).to_string());
        self.added.insert(style, first);
        Some(first)
    }

    pub fn changed(&self) -> bool {
        #[cfg(feature = "edit")]
        if !self.styled.is_empty() {
            return true;
        }
        !self.added.is_empty()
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
            return (number::weight(s) <= 15).then_some(Typed::Number);
        }
        Value::Int(n) => {
            let text = n.to_string();
            out.extend_from_slice(text.as_bytes());
            return (number::weight(&text) <= 15).then_some(Typed::Number);
        }
        Value::Money(amount, currency) => {
            let Some(decimals) = number::decimals(currency) else {
                return Some(Typed::Bad(Wrong::Currency));
            };
            number::scaled(*amount, decimals, out);
            let long = std::str::from_utf8(out).map_or(0, number::weight);
            return (long <= 15).then_some(Typed::Number);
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

#[cfg(feature = "edit")]
impl Styles {
    /// A look like another but for what `style` says.
    pub fn styled(&mut self, base: u32, style: &crate::Style) -> Option<u32> {
        let key = (base, style.clone());
        if let Some(n) = self.styled.get(&key) {
            return Some(*n);
        }
        let look = *self.looks.get(base as usize)?;
        let root = self.tree.root();
        let prefix = {
            let name = self.tree.tag(root).name();
            let name = name.strip_suffix(b"styleSheet").unwrap_or_default();
            String::from_utf8_lossy(name).into_owned()
        };
        let id = |tree: &Tree, name: &[u8]| tree.tag(look).number(name).unwrap_or(0);
        let mut says: Vec<(&str, &str, u32)> = Vec::new();
        let color = |rgb: u32| format!("rgb=\"FF{:06X}\"", rgb & 0xFF_FFFF);
        let letters = style.bold || style.italic || style.strike || style.underline;
        if letters || style.size.is_some() || style.color.is_some() {
            let fonts = self.tree.child(root, b"fonts")?;
            let before = id(&self.tree, b"fontId") as usize;
            let mut parts: Vec<(usize, Vec<u8>)> = Vec::new();
            if let Some(font) = self.tree.elements(fonts).nth(before) {
                for kid in self.tree.elements(font) {
                    let at = FONT.iter().position(|n| *n == self.tree.local(kid));
                    let mut bytes = Vec::new();
                    self.tree.write(kid, &mut bytes);
                    parts.push((at.unwrap_or(FONT.len()), bytes));
                }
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
            let n = self.listed(fonts, &format!("{prefix}font"), &inside);
            says.push(("fontId", "applyFont", n));
        }
        if let Some(rgb) = style.fill {
            let fills = self.tree.child(root, b"fills")?;
            let inside = format!(
                "<{prefix}patternFill patternType=\"solid\"><{prefix}fgColor {}/><{prefix}bgColor indexed=\"64\"/></{prefix}patternFill>",
                color(rgb)
            );
            let n = self.listed(fills, &format!("{prefix}fill"), inside.as_bytes());
            says.push(("fillId", "applyFill", n));
        }
        if let Some(lines) = style.border {
            let borders = self.tree.child(root, b"borders")?;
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
            let n = self.listed(borders, &format!("{prefix}border"), inside.as_bytes());
            says.push(("borderId", "applyBorder", n));
        }
        if let Some(format) = &style.format {
            let n = self.numbered(root, &prefix, format);
            says.push(("numFmtId", "applyNumberFormat", n));
        }
        let new = self.copied(look)?;
        for (name, applies, n) in says {
            self.tree.set(new, name, &n.to_string());
            self.tree.set(new, applies, "1");
        }
        if style.align.is_some() || style.wrap || style.middle {
            self.aligned(new, &prefix, style);
        }
        let n = self.looks.len() as u32;
        self.looks.push(new);
        self.tree.set(self.cells, "count", &(n + 1).to_string());
        self.styled.insert(key, n);
        Some(n)
    }

    /// Puts something at the end of a list and gives its number in it.
    fn listed(&mut self, list: u32, name: &str, inside: &[u8]) -> u32 {
        let n = self.tree.elements(list).count() as u32;
        // What was put there before stands as bytes, not as elements.
        let more = self.lists.entry(list).or_insert(0);
        let n = n + *more;
        *more += 1;
        let bytes = [
            format!("<{name}>").as_bytes(),
            inside,
            format!("</{name}>").as_bytes(),
        ]
        .concat();
        self.tree.insert(list, &bytes, &[b"extLst"]);
        self.tree.set(list, "count", &(n + 1).to_string());
        n
    }

    /// The number of a format, of a new one if it is not there.
    fn numbered(&mut self, root: u32, prefix: &str, format: &str) -> u32 {
        if format == "@" {
            return 49;
        }
        let list = self.tree.child(root, b"numFmts");
        let list = list.unwrap_or_else(|| {
            let kids = self.tree.kids(root).to_vec();
            let open = self
                .tree
                .add(format!("<{prefix}numFmts count=\"0\">").as_bytes());
            let close = self.tree.add(format!("</{prefix}numFmts>").as_bytes());
            let new = self.tree.node(root, What::Element(open, close), Vec::new());
            self.tree.set_kids(root, [&[new], kids.as_slice()].concat());
            new
        });
        let known = |tree: &Tree| {
            let mut all = tree.elements(list);
            all.find(|f| tree.tag(*f).text(b"formatCode").as_deref() == Some(format))
                .and_then(|f| tree.tag(f).number(b"numFmtId"))
        };
        if let Some(n) = known(&self.tree) {
            return n;
        }
        let n = self.next_format.unwrap_or_else(|| {
            let ids = self.own.keys().copied().max().unwrap_or(0);
            ids.max(163) + 1
        });
        self.next_format = Some(n + 1);
        let mut line = format!("<{prefix}numFmt numFmtId=\"{n}\" formatCode=\"").into_bytes();
        xml::escape(format, &mut line);
        line.extend_from_slice(b"\"/>");
        self.tree.insert(list, &line, &[]);
        let more = self.lists.entry(list).or_insert(0);
        *more += 1;
        let count = self.tree.elements(list).count() as u32 + *more;
        self.tree.set(list, "count", &count.to_string());
        self.own.insert(n, date::shows(format));
        n
    }

    /// A copy of a look at the end of all.
    fn copied(&mut self, look: u32) -> Option<u32> {
        let mut bytes = Vec::new();
        self.tree.write(look, &mut bytes);
        // Read again, so that it can be changed on its own.
        let small = Tree::parse(bytes)?;
        let top = small.root();
        let What::Element(open, close) = small.what(top) else {
            return None;
        };
        let (open, close) = (
            open.of(&small.bytes).to_vec(),
            close.of(&small.bytes).to_vec(),
        );
        let mut inside = Vec::new();
        for kid in small.kids(top) {
            let mut bytes = Vec::new();
            small.write(*kid, &mut bytes);
            inside.push((small.local(*kid).to_vec(), bytes));
        }
        let open = self.tree.add(&open);
        let close = if close.is_empty() {
            crate::tree::Span::default()
        } else {
            self.tree.add(&close)
        };
        let new = self
            .tree
            .node(self.cells, What::Element(open, close), Vec::new());
        for (name, bytes) in inside {
            // What says where letters stand is found again by its tag.
            if name == b"alignment" {
                let span = self.tree.add(&bytes);
                let kid = self.tree.node(
                    new,
                    What::Element(span, crate::tree::Span::default()),
                    Vec::new(),
                );
                self.push_kid(new, kid);
            } else {
                self.tree.insert(new, &bytes, &[]);
            }
        }
        self.push_kid(self.cells, new);
        Some(new)
    }

    fn push_kid(&mut self, up: u32, kid: u32) {
        if let Some(node) = self.tree.nodes.get_mut(up as usize) {
            node.kids.push(kid);
        }
    }

    fn aligned(&mut self, look: u32, prefix: &str, style: &crate::Style) {
        self.tree.set(look, "applyAlignment", "1");
        let id = self.tree.child(look, b"alignment").unwrap_or_else(|| {
            let kids = self.tree.kids(look).to_vec();
            // Makes room, if there was nothing in it.
            let nothing = self.tree.insert(look, b"", &[]);
            self.tree.remove(nothing);
            let span = self.tree.add(format!("<{prefix}alignment/>").as_bytes());
            let new = self.tree.node(
                look,
                What::Element(span, crate::tree::Span::default()),
                Vec::new(),
            );
            self.tree.set_kids(look, [&[new], kids.as_slice()].concat());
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
    let new = tree.node(root, What::Bytes(span), Vec::new());
    let mut kids = tree.kids(root).to_vec();
    let before = |k: &u32| {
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
    let at = kids.iter().position(before).unwrap_or(kids.len());
    kids.insert(at, new);
    tree.set_kids(root, kids);
}

/// The sheets of a workbook with the number of their relation, and whether it counts from 1904.
pub(crate) fn names(tree: &Tree) -> (Vec<(String, String)>, bool) {
    let root = tree.root();
    let sheets = tree.child(root, b"sheets").map_or_else(Vec::new, |all| {
        tree.elements(all)
            .filter_map(|s| {
                let t = tree.tag(s);
                let id = t.attributes().find(|(n, _)| n.ends_with(b":id"))?.1;
                let mut text = String::new();
                xml::unescape(id, &mut text).then_some((t.text(b"name")?, text))
            })
            .collect()
    });
    let props = tree.child(root, b"workbookPr");
    (
        sheets,
        props.is_some_and(|p| tree.tag(p).yes(b"date1904", false)),
    )
}
