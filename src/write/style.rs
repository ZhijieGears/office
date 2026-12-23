//! How cells look, and the part of a workbook that says so.

use std::collections::HashMap;
use std::hash::Hash;
use std::io::Write;

use super::{HEAD, MAIN};
use crate::error::Wrong;
use crate::xml::escape;

/// Where a text stands in its cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Align {
    /// To the left, as texts do.
    Left,
    /// In the middle.
    Center,
    /// To the right, as numbers do.
    Right,
}

/// Lines around a cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Border {
    /// A thin line above, as over a sum.
    Above,
    /// Thin lines on all sides.
    Around,
}

/// How a cell looks. What is not said stays as it is: a cell over its row, a row over its column.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Style {
    /// Bold.
    pub bold: bool,
    /// Italic.
    pub italic: bool,
    /// Underlined.
    pub underline: bool,
    /// Struck through.
    pub strike: bool,
    /// Size of the letters in points; 11 if not said.
    pub size: Option<u8>,
    /// Colour of the letters: `0xC00000` is a dark red.
    pub color: Option<u32>,
    /// Colour behind them.
    pub fill: Option<u32>,
    /// Where they stand.
    pub align: Option<Align>,
    /// Halfway up the cell instead of at its foot.
    pub middle: bool,
    /// Breaks long texts into lines.
    pub wrap: bool,
    /// Lines around the cell.
    pub border: Option<Border>,
    /// A number format of Excel.
    pub format: Option<String>,
}

impl Style {
    /// This one, and where it says nothing, the other.
    pub(crate) fn over(&self, below: &Self) -> Self {
        Self {
            bold: self.bold || below.bold,
            italic: self.italic || below.italic,
            underline: self.underline || below.underline,
            strike: self.strike || below.strike,
            size: self.size.or(below.size),
            color: self.color.or(below.color),
            fill: self.fill.or(below.fill),
            align: self.align.or(below.align),
            middle: self.middle || below.middle,
            wrap: self.wrap || below.wrap,
            border: self.border.or(below.border),
            format: self.format.clone().or_else(|| below.format.clone()),
        }
    }

    fn font(&self) -> String {
        let mut out = String::new();
        for (yes, tag) in [
            (self.bold, "<b/>"),
            (self.italic, "<i/>"),
            (self.strike, "<strike/>"),
            (self.underline, "<u/>"),
        ] {
            if yes {
                out.push_str(tag);
            }
        }
        out
    }
}

fn color(rgb: u32) -> String {
    format!("FF{:06X}", rgb & 0xFF_FFFF)
}

/// A style, and whether people may type into the cell though the sheet is protected.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct Look {
    pub style: Style,
    pub open: bool,
}

/// The looks of a workbook by their numbers.
#[derive(Debug)]
pub(crate) struct Looks {
    all: Vec<Look>,
    by: HashMap<Look, u32>,
    /// Looks of rules, which say only what is different.
    rules: List<Style>,
}

/// Things that are kept once, by their numbers.
#[derive(Debug)]
struct List<T> {
    all: Vec<T>,
    by: HashMap<T, usize>,
}

impl<T: Clone + Eq + Hash> List<T> {
    fn new(all: impl IntoIterator<Item = T>) -> Self {
        let mut list = Self {
            all: Vec::new(),
            by: HashMap::new(),
        };
        for one in all {
            list.place(one);
        }
        list
    }

    /// Where something is; put at the end if it is not there.
    fn place(&mut self, one: T) -> usize {
        if let Some(n) = self.by.get(&one) {
            return *n;
        }
        let n = self.all.len();
        self.all.push(one.clone());
        self.by.insert(one, n);
        n
    }
}

/// Whether a workbook opens with a number format: what it begins ends, and it is not too long.
pub(crate) fn formats(format: &str) -> bool {
    let mut parts = 1;
    let mut chars = format.chars();
    while let Some(c) = chars.next() {
        let whole = match c {
            ';' => {
                parts += 1;
                parts <= 4
            }
            '"' => chars.any(|c| c == '"'),
            '[' => chars.any(|c| c == ']'),
            // What is behind these is shown as it stands, left free or repeated.
            '\\' | '_' | '*' => chars.next().is_some(),
            _ => true,
        };
        if !whole {
            return false;
        }
    }
    format.encode_utf16().count() <= 255 && format.chars().all(crate::xml::allowed)
}

/// More a workbook cannot have.
const MOST: usize = 64_000;

impl Looks {
    pub fn new() -> Self {
        // The first is that of cells without one.
        Self {
            all: vec![Look::default()],
            by: HashMap::from([(Look::default(), 0)]),
            rules: List::new([]),
        }
    }

    /// The number of a look.
    pub fn of(&mut self, look: Look) -> Result<u32, Wrong> {
        if let Some(n) = self.by.get(&look) {
            return Ok(*n);
        }
        if look.style.format.as_deref().is_some_and(|f| !formats(f)) {
            return Err(Wrong::Format);
        }
        let n = self.all.len();
        if n >= MOST {
            return Err(Wrong::Styles);
        }
        self.all.push(look.clone());
        self.by.insert(look, n as u32);
        Ok(n as u32)
    }

    pub fn rule(&mut self, style: &Style) -> Result<usize, Wrong> {
        if style.format.as_deref().is_some_and(|f| !formats(f)) {
            return Err(Wrong::Format);
        }
        Ok(self.rules.place(style.clone()))
    }

    pub fn written(&self) -> Vec<u8> {
        let mut out = format!("{HEAD}<styleSheet xmlns=\"{MAIN}\">").into_bytes();
        let mut formats: List<&str> = List::new([]);
        let mut fonts = List::new([font(&Style::default())]);
        let mut fills = List::new([
            "<patternFill patternType=\"none\"/>".to_owned(),
            "<patternFill patternType=\"gray125\"/>".to_owned(),
        ]);
        let mut borders = List::new([border(None)]);
        let mut cells = Vec::new();
        for Look { style, open } in &self.all {
            let format = match style.format.as_deref() {
                None | Some("") => 0,
                Some(format) => known(format).unwrap_or_else(|| 164 + formats.place(format)),
            };
            let font = fonts.place(font(style));
            let fill = style.fill.map_or(0, |rgb| {
                let rgb = color(rgb);
                fills.place(format!("<patternFill patternType=\"solid\"><fgColor rgb=\"{rgb}\"/><bgColor indexed=\"64\"/></patternFill>"))
            });
            let border = borders.place(border(style.border));
            // Writing into a Vec never fails.
            let _ = write!(
                cells,
                "<xf numFmtId=\"{format}\" fontId=\"{font}\" fillId=\"{fill}\" borderId=\"{border}\" xfId=\"0\""
            );
            for (n, what) in [
                (format, "NumberFormat"),
                (font, "Font"),
                (fill, "Fill"),
                (border, "Border"),
            ] {
                if n > 0 {
                    let _ = write!(cells, " apply{what}=\"1\"");
                }
            }
            let aligned = style.wrap || style.middle || style.align.is_some();
            if !aligned && !open {
                cells.extend_from_slice(b"/>");
                continue;
            }
            if aligned {
                cells.extend_from_slice(b" applyAlignment=\"1\"");
            }
            if *open {
                cells.extend_from_slice(b" applyProtection=\"1\"");
            }
            cells.push(b'>');
            if aligned {
                cells.extend_from_slice(b"<alignment");
                if let Some(align) = style.align {
                    let to = match align {
                        Align::Left => "left",
                        Align::Center => "center",
                        Align::Right => "right",
                    };
                    let _ = write!(cells, " horizontal=\"{to}\"");
                }
                if style.middle {
                    cells.extend_from_slice(b" vertical=\"center\"");
                } else if style.wrap {
                    cells.extend_from_slice(b" vertical=\"top\"");
                }
                if style.wrap {
                    cells.extend_from_slice(b" wrapText=\"1\"");
                }
                cells.extend_from_slice(b"/>");
            }
            if *open {
                cells.extend_from_slice(b"<protection locked=\"0\"/>");
            }
            cells.extend_from_slice(b"</xf>");
        }
        if !formats.all.is_empty() {
            let _ = write!(out, "<numFmts count=\"{}\">", formats.all.len());
            for (n, format) in formats.all.iter().enumerate() {
                let _ = write!(out, "<numFmt numFmtId=\"{}\" formatCode=\"", 164 + n);
                escape(format, &mut out);
                out.extend_from_slice(b"\"/>");
            }
            out.extend_from_slice(b"</numFmts>");
        }
        for (all, many, one) in [
            (&fonts.all, "fonts", "font"),
            (&fills.all, "fills", "fill"),
            (&borders.all, "borders", "border"),
        ] {
            let _ = write!(out, "<{many} count=\"{}\">", all.len());
            for inside in all {
                let _ = write!(out, "<{one}>{inside}</{one}>");
            }
            let _ = write!(out, "</{many}>");
        }
        let _ = write!(
            out,
            "<cellStyleXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/></cellStyleXfs><cellXfs count=\"{}\">",
            self.all.len()
        );
        out.extend_from_slice(&cells);
        out.extend_from_slice(b"</cellXfs><cellStyles count=\"1\"><cellStyle name=\"Normal\" xfId=\"0\" builtinId=\"0\"/></cellStyles>");
        if !self.rules.all.is_empty() {
            let _ = write!(out, "<dxfs count=\"{}\">", self.rules.all.len());
            for (n, style) in self.rules.all.iter().enumerate() {
                out.extend_from_slice(b"<dxf>");
                rule(300 + n, style, &mut out);
                out.extend_from_slice(b"</dxf>");
            }
            out.extend_from_slice(b"</dxfs>");
        }
        out.extend_from_slice(b"</styleSheet>");
        out
    }
}

/// The numbers of formats every workbook has. The two for days and times look as the reader's country writes them.
fn known(format: &str) -> Option<usize> {
    match format {
        "mm-dd-yy" => Some(14),
        "m/d/yy h:mm" => Some(22),
        "@" => Some(49),
        _ => None,
    }
}

fn font(style: &Style) -> String {
    let mut out = style.font();
    out.push_str(&format!(
        "<sz val=\"{}\"/>",
        style.size.unwrap_or(11).max(1)
    ));
    if let Some(rgb) = style.color {
        out.push_str(&format!("<color rgb=\"{}\"/>", color(rgb)));
    }
    out.push_str("<name val=\"Calibri\"/><family val=\"2\"/>");
    out
}

fn border(border: Option<Border>) -> String {
    let side = |name: &str, line: bool| {
        if line {
            format!("<{name} style=\"thin\"><color auto=\"1\"/></{name}>")
        } else {
            format!("<{name}/>")
        }
    };
    let around = border == Some(Border::Around);
    let above = around || border == Some(Border::Above);
    [
        side("left", around),
        side("right", around),
        side("top", above),
        side("bottom", around),
        "<diagonal/>".to_owned(),
    ]
    .concat()
}

/// What a rule changes; the size of letters and where they stand it cannot.
fn rule(number: usize, style: &Style, out: &mut Vec<u8>) {
    let mut font = style.font();
    if let Some(rgb) = style.color {
        font.push_str(&format!("<color rgb=\"{}\"/>", color(rgb)));
    }
    if !font.is_empty() {
        out.extend_from_slice(format!("<font>{font}</font>").as_bytes());
    }
    if let Some(format) = &style.format {
        out.extend_from_slice(format!("<numFmt numFmtId=\"{number}\" formatCode=\"").as_bytes());
        escape(format, out);
        out.extend_from_slice(b"\"/>");
    }
    if let Some(rgb) = style.fill {
        // In a rule the colour of a plain filling is the one behind, unlike in a cell.
        out.extend_from_slice(
            format!(
                "<fill><patternFill patternType=\"solid\"><bgColor rgb=\"{}\"/></patternFill></fill>",
                color(rgb)
            )
            .as_bytes(),
        );
    }
    if let Some(lines) = style.border {
        let inside = border(Some(lines)).replace("<diagonal/>", "");
        out.extend_from_slice(format!("<border>{inside}</border>").as_bytes());
    }
}
