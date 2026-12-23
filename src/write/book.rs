use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::io::Write;

use jiff::civil::DateTime;

use super::behind::{self, Lying, Note, Range, TableColumn};
use super::rules;
use super::style::{Look, Looks, formats};
use super::{
    Border, Column, HEAD, MAIN, OFFICE, PACKAGE, Paper, RowOptions, SheetOptions, Style, Total,
    Value, WorkbookOptions,
};
use crate::date;
use crate::error::{Error, Limit, Wrong};
use crate::number::{self, Tally};
use crate::picture::Look as Picture;
use crate::xml::{allowed, escape};
use crate::zip;

/// The size of a sheet (ISO/IEC 29500-1 18.3.1.73 and 18.3.1.4).
pub(crate) const ROWS: u32 = 1_048_576;
pub(crate) const COLUMNS: usize = 16_384;
pub(crate) const TEXT: usize = 32_767;
pub(crate) const LINKS: usize = 65_530;
/// Rows looked at for how wide the columns are, and the bytes they may have.
const LOOKED_AT: u32 = 1000;
const FULL: usize = 64 << 10;
const HELD: usize = 1 << 20;
/// The height of a row with a picture, and of one without anything special, in points.
const PICTURED: f64 = 60.0;
const HEIGHT: f64 = 15.0;

/// The sheet of what people may choose from.
const CHOICES: &str = "_choices";

/// What a value is, for how it looks; the currency of an amount.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Sort {
    Text,
    Link,
    Number,
    Money([u8; 3]),
    Date,
    DateTime,
    Time,
    Duration,
    Bool,
}

struct Place {
    column: Column,
    letters: String,
    widest: usize,
    /// Looks of this column found before.
    looks: Vec<(Sort, u32)>,
    tally: Tally,
}

/// Where the links and totals of a cell go.
type Beside<'o> = (
    &'o mut Vec<(String, String)>,
    &'o mut Vec<(usize, number::Add)>,
);

/// How a cell differs from what its column says.
#[derive(Default)]
struct How<'v> {
    row: Option<&'v Style>,
    own: Option<&'v Style>,
    middle: bool,
    formula: Option<Cow<'v, str>>,
}

/// First row and column, last row and column.
type Area = (u32, usize, u32, usize);

struct Shown {
    row: u32,
    column: usize,
    /// Which of the pictures.
    picture: usize,
    height: f64,
}

struct Open {
    options: SheetOptions,
    places: Vec<Place>,
    /// Rows written so far, and the one with the names of the columns; 0 if there is none.
    rows: u32,
    head: u32,
    /// Rows wait in `text` until the columns are known to be so wide.
    held: bool,
    /// The deepest a row can be folded away.
    level: u8,
    links: Vec<(String, String)>,
    notes: Vec<Note>,
    merged: Vec<Area>,
    /// Where the first of its choices is among all.
    choices: usize,
    /// By column: the row down to which it is covered by a cell above.
    covered: Vec<u32>,
    shown: Vec<Shown>,
    pictures: Vec<(Vec<u8>, Picture)>,
    /// The places of those with the same sum and length.
    alike: HashMap<(u32, usize), Vec<usize>>,
    /// The last row there may be: a total needs one below.
    most: u32,
    /// What the row being written adds to the totals.
    adds: Vec<(usize, number::Add)>,
}

/// How much there was of everything before a row.
struct Mark {
    text: usize,
    links: usize,
    notes: usize,
    merged: usize,
    shown: usize,
}

/// How many there are of the parts that are numbered through the whole file.
#[derive(Default)]
struct Counts {
    drawings: usize,
    pictures: usize,
    charts: usize,
    notes: usize,
    tables: usize,
    /// Blocks of numbers for the boxes of notes.
    blocks: u32,
}

pub(crate) struct Book<W: Write> {
    zip: zip::Writer<W>,
    options: WorkbookOptions,
    /// The names of the sheets, and whether they are hidden.
    names: Vec<(String, bool)>,
    /// The names in small letters, and the first sheet that is not hidden.
    known: HashSet<String>,
    seen: Option<usize>,
    open: Option<Open>,
    text: Vec<u8>,
    looks: Looks,
    /// What people may choose from, in the order of the columns that ask for it.
    choices: Vec<Vec<String>>,
    /// What each part is, and names the workbook has.
    types: String,
    defined: String,
    counts: Counts,
    formulas: bool,
}

const SHEET: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml";
const DRAWN: &str = "application/vnd.openxmlformats-officedocument";

impl<W: Write> Book<W> {
    pub fn new(out: W, options: &WorkbookOptions) -> Result<Self, Error> {
        let mut zip = zip::Writer::new(out, options.level.clamp(1, 9));
        // Programs that tell what a file is by its first bytes look at the first two parts, and whether the third is in `xl/`. What each part
        // is, is only known at the end, and stands there.
        let root = format!(
            "{HEAD}<Relationships xmlns=\"{PACKAGE}/relationships\"><Relationship Id=\"rId1\" Type=\"{OFFICE}/officeDocument\" Target=\"xl/workbook.xml\"/>\
             <Relationship Id=\"rId2\" Type=\"{PACKAGE}/relationships/metadata/core-properties\" Target=\"docProps/core.xml\"/></Relationships>"
        );
        zip.part("_rels/.rels", root.as_bytes())?;
        zip.part("docProps/core.xml", &core(options))?;
        Ok(Self {
            zip,
            options: options.clone(),
            names: Vec::new(),
            known: HashSet::new(),
            seen: None,
            open: None,
            text: Vec::with_capacity(FULL * 2),
            looks: Looks::new(),
            choices: Vec::new(),
            types: String::new(),
            defined: String::new(),
            counts: Counts::default(),
            formulas: false,
        })
    }

    pub fn sheet(&mut self, options: SheetOptions, columns: Vec<Column>) -> Result<(), Error> {
        let name = options.name.as_str();
        let small = name.to_lowercase();
        if name == CHOICES
            || !(1..=31).contains(&name.encode_utf16().count())
            || name.contains(['[', ']', ':', '*', '?', '/', '\\'])
            || name.starts_with('\'')
            || name.ends_with('\'')
            || !name.chars().all(|c| allowed(c) && !c.is_control())
            || self.known.contains(&small)
        {
            return Err(Error::BadName(name.to_owned()));
        }
        if columns.len() > COLUMNS {
            return Err(Error::TooLarge(Limit::Columns));
        }
        if options.table {
            let mut names = HashSet::new();
            for column in &columns {
                let long = column.name.encode_utf16().count() > 255;
                if long || column.name.is_empty() || !names.insert(column.name.to_lowercase()) {
                    return Err(Error::BadName(column.name.clone()));
                }
            }
        }
        check(&options, &columns)?;
        let asked = columns.iter().filter(|c| !c.choices.is_empty()).count();
        // They stand side by side in one sheet.
        if self.choices.len() + asked > COLUMNS {
            return Err(Error::TooLarge(Limit::Columns));
        }
        self.close()?;
        self.begin(options, columns)
    }

    fn begin(&mut self, options: SheetOptions, columns: Vec<Column>) -> Result<(), Error> {
        let sheet = self.names.len();
        let first = self.choices.len();
        for c in columns.iter().filter(|c| !c.choices.is_empty()) {
            self.choices.push(c.choices.clone());
        }
        let totals = u32::from(columns.iter().any(|c| c.total.is_some()));
        let places = columns.into_iter().enumerate().map(|(n, column)| Place {
            column,
            letters: letters(n),
            widest: 0,
            looks: Vec::new(),
            tally: Tally::default(),
        });
        let mut open = Open {
            places: places.collect(),
            options,
            rows: 0,
            head: 0,
            held: true,
            level: 0,
            links: Vec::new(),
            notes: Vec::new(),
            merged: Vec::new(),
            choices: first,
            covered: Vec::new(),
            shown: Vec::new(),
            pictures: Vec::new(),
            alike: HashMap::new(),
            most: ROWS - totals,
            adds: Vec::new(),
        };
        if !open.options.hidden && self.seen.is_none() {
            self.seen = Some(sheet);
        }
        self.known.insert(open.options.name.to_lowercase());
        self.names
            .push((open.options.name.clone(), open.options.hidden));
        let part = format!("xl/worksheets/sheet{}.xml", self.names.len());
        self.is(&part, &format!("{SHEET}.worksheet+xml"));
        self.zip.begin(&part)?;
        self.above(&mut open)?;
        self.open = Some(open);
        Ok(())
    }

    fn is(&mut self, part: &str, what: &str) {
        self.types.push_str(&format!(
            "<Override PartName=\"/{part}\" ContentType=\"{what}\"/>"
        ));
    }

    fn look(&mut self, style: Style, open: bool) -> Result<u32, Wrong> {
        self.looks.of(Look { style, open })
    }

    /// Writes what stands above the rows: titles, names several columns share, and the names of the columns.
    fn above(&mut self, open: &mut Open) -> Result<(), Error> {
        let bad = |row: u32, column: usize| {
            move |wrong| Error::BadValue {
                row: row.into(),
                column,
                wrong,
            }
        };
        for (n, title) in open.options.titles.iter().enumerate() {
            open.rows += 1;
            let row = open.rows;
            let style = Style {
                bold: n == 0,
                size: (n == 0).then_some(14),
                ..Style::default()
            };
            let look = self.look(style, false).map_err(bad(row, 0))?;
            let _ = write!(self.text, "<row r=\"{row}\">");
            if !title.is_empty() {
                let row_text = row.to_string();
                text_cell(&mut self.text, "A", row_text.as_bytes(), look, title)
                    .map_err(bad(row, 0))?;
            }
            self.text.extend_from_slice(b"</row>");
        }
        if open.places.iter().all(|p| p.column.name.is_empty()) {
            return Ok(());
        }
        let header = open.options.header.clone();
        if open.places.iter().any(|p| p.column.under.is_some()) {
            open.rows += 1;
            let row = open.rows;
            let row_text = row.to_string();
            let style = Style {
                align: Some(super::Align::Center),
                ..header.clone()
            };
            let look = self.look(style, false).map_err(bad(row, 0))?;
            let _ = write!(self.text, "<row r=\"{row}\">");
            let mut from = 0;
            for run in open
                .places
                .chunk_by(|a, b| a.column.under.is_some() && a.column.under == b.column.under)
            {
                if let Some(name) = run.first().and_then(|p| p.column.under.as_deref()) {
                    for (n, place) in run.iter().enumerate() {
                        let at = row_text.as_bytes();
                        if n == 0 {
                            text_cell(&mut self.text, &place.letters, at, look, name)
                                .map_err(bad(row, from))?;
                        } else {
                            open_cell(&mut self.text, &place.letters, at, look);
                            self.text.extend_from_slice(b"/>");
                        }
                    }
                    if run.len() > 1 {
                        open.merged.push((row, from, row, from + run.len() - 1));
                    }
                }
                from += run.len();
            }
            self.text.extend_from_slice(b"</row>");
        }
        open.rows += 1;
        open.head = open.rows;
        let row = open.head;
        let look = self.look(header, false).map_err(bad(row, 0))?;
        let row_text = row.to_string();
        let _ = write!(self.text, "<row r=\"{row}\">");
        for (column, place) in open.places.iter_mut().enumerate() {
            let name = place.column.name.as_str();
            if !name.is_empty() {
                place.widest = wide(name);
                text_cell(
                    &mut self.text,
                    &place.letters,
                    row_text.as_bytes(),
                    look,
                    name,
                )
                .map_err(bad(row, column))?;
            }
        }
        self.text.extend_from_slice(b"</row>");
        Ok(())
    }

    pub fn next_row(&self) -> u64 {
        self.open.as_ref().map_or(0, |o| u64::from(o.rows) + 1)
    }

    pub fn row<'v>(
        &mut self,
        options: Option<&RowOptions>,
        values: impl Iterator<Item = Value<'v>>,
    ) -> Result<(), Error> {
        let Some(mut open) = self.open.take() else {
            return Err(Error::NoSheet);
        };
        let done = self.put(&mut open, options, values);
        self.open = Some(open);
        done
    }

    fn put<'v>(
        &mut self,
        open: &mut Open,
        options: Option<&RowOptions>,
        values: impl Iterator<Item = Value<'v>>,
    ) -> Result<(), Error> {
        if open.rows >= open.most {
            return Err(Error::TooLarge(Limit::Rows));
        }
        let before = Mark {
            text: self.text.len(),
            links: open.links.len(),
            notes: open.notes.len(),
            merged: open.merged.len(),
            shown: open.shown.len(),
        };
        let mut digits = [0; 10];
        let digits = decimal(open.rows + 1, &mut digits);
        self.text.extend_from_slice(b"<row r=\"");
        self.text.extend_from_slice(digits);
        self.text.push(b'"');
        let attributes = self.text.len();
        self.text.push(b'>');
        let mut next = 0;
        for (column, value) in values.enumerate() {
            next = column + 1;
            let plain = options.is_none() && open.covered.is_empty();
            let done = match value {
                Value::Styled(..)
                | Value::Noted(..)
                | Value::Over(..)
                | Value::Formula(..)
                | Value::Picture(_) => self.dressed(open, column, digits, value, options),
                _ if !plain => self.dressed(open, column, digits, value, options),
                Value::Empty
                | Value::Text(_)
                | Value::Number(_)
                | Value::Int(_)
                | Value::Money(..)
                | Value::Bool(_)
                | Value::Date(_)
                | Value::DateTime(_)
                | Value::Time(_)
                | Value::Duration(_)
                | Value::Link(..) => match open.places.get_mut(column) {
                    Some(place) => {
                        let held = open.held;
                        let to = (&mut open.links, &mut open.adds);
                        self.cell(place, column, digits, value, None, held, to)
                    }
                    None => Err(Wrong::Columns),
                },
            };
            if let Err(wrong) = done {
                self.back(open, &before);
                let row = u64::from(open.rows) + 1;
                return Err(Error::BadValue { row, column, wrong });
            }
        }
        if let Some(options) = options {
            // A row that looks different does so to its end.
            if options.style != Style::default() {
                for column in next..open.places.len() {
                    if let Err(wrong) =
                        self.dressed(open, column, digits, Value::Empty, Some(options))
                    {
                        self.back(open, &before);
                        let row = u64::from(open.rows) + 1;
                        return Err(Error::BadValue { row, column, wrong });
                    }
                }
            }
        }
        let pictured = open.shown.len() > before.shown;
        if options.is_some() || pictured {
            let of = options.cloned().unwrap_or_default();
            let height = of.height.or(pictured.then_some(PICTURED));
            let mut said = Vec::new();
            if let Some(height) = height {
                if !(0.0..f64::INFINITY).contains(&height) {
                    self.back(open, &before);
                    return Err(Error::BadValue {
                        row: u64::from(open.rows) + 1,
                        column: 0,
                        wrong: Wrong::Size,
                    });
                }
                let height = height.min(409.0);
                let _ = write!(said, " ht=\"{height}\" customHeight=\"1\"");
            }
            if of.level > 0 {
                let level = of.level.min(7);
                open.level = open.level.max(level);
                let _ = write!(said, " outlineLevel=\"{level}\"");
            }
            if of.hidden {
                said.extend_from_slice(b" hidden=\"1\"");
            }
            self.text.splice(attributes..attributes, said);
        }
        self.text.extend_from_slice(b"</row>");
        open.rows += 1;
        for (column, add) in open.adds.drain(..) {
            if let Some(place) = open.places.get_mut(column) {
                place.tally.add(add);
            }
        }
        if open.held {
            if open.rows > LOOKED_AT || self.text.len() > HELD {
                self.release(open)?;
            }
        } else if self.text.len() > FULL {
            self.zip.write(&self.text)?;
            self.text.clear();
        }
        Ok(())
    }

    /// Forgets a row that cannot be written.
    fn back(&mut self, open: &mut Open, to: &Mark) {
        self.text.truncate(to.text);
        open.links.truncate(to.links);
        open.notes.truncate(to.notes);
        open.shown.truncate(to.shown);
        for (row, left, _, right) in open.merged.drain(to.merged..) {
            for covered in open.covered.iter_mut().take(right + 1).skip(left) {
                *covered = row - 1;
            }
        }
        open.adds.clear();
    }

    /// Writes a cell that something is said of.
    fn dressed<'v>(
        &mut self,
        open: &mut Open,
        column: usize,
        digits: &[u8],
        value: Value<'v>,
        options: Option<&'v RowOptions>,
    ) -> Result<(), Wrong> {
        if column >= open.places.len() {
            return Err(Wrong::Columns);
        }
        let row = open.rows + 1;
        let mut how = How {
            row: options
                .map(|o| &o.style)
                .filter(|s| **s != Style::default()),
            ..How::default()
        };
        let mut value = value;
        loop {
            value = match value {
                Value::Styled(inner, style) => {
                    how.own = Some(style);
                    *inner
                }
                Value::Noted(inner, note) => {
                    if note.encode_utf16().count() > TEXT {
                        return Err(Wrong::Long);
                    }
                    match open.notes.last_mut() {
                        // A cell has room for one.
                        Some((r, c, before)) if (*r, *c) == (row, column) => {
                            before.push('\n');
                            before.push_str(note);
                        }
                        _ => open.notes.push((row, column, note.to_owned())),
                    }
                    *inner
                }
                Value::Over(inner, rows, columns) => {
                    let (rows, columns) = (rows.max(1), columns.max(1));
                    cover(open, (row, column), rows, columns)?;
                    how.middle = rows > 1;
                    *inner
                }
                Value::Formula(formula, inner) => {
                    self.formulas = true;
                    how.formula = Some(rules::kept(formula)?);
                    *inner
                }
                Value::Picture(bytes) => {
                    let picture = Picture::of(bytes).ok_or(Wrong::Picture)?;
                    let sum = (crc32fast::hash(bytes), bytes.len());
                    let alike = open.alike.entry(sum).or_default();
                    let is = |n: &&usize| open.pictures.get(**n).is_some_and(|(b, _)| b == bytes);
                    let picture = alike.iter().find(is).copied().unwrap_or_else(|| {
                        open.pictures.push((bytes.to_vec(), picture));
                        alike.push(open.pictures.len() - 1);
                        open.pictures.len() - 1
                    });
                    let height = options.and_then(|o| o.height).unwrap_or(PICTURED);
                    open.shown.push(Shown {
                        row,
                        column,
                        picture,
                        height,
                    });
                    if let Some(place) = open.places.get_mut(column) {
                        place.widest = place.widest.max(12);
                    }
                    Value::Empty
                }
                plain @ (Value::Empty
                | Value::Text(_)
                | Value::Number(_)
                | Value::Int(_)
                | Value::Money(..)
                | Value::Bool(_)
                | Value::Date(_)
                | Value::DateTime(_)
                | Value::Time(_)
                | Value::Duration(_)
                | Value::Link(..)) => {
                    value = plain;
                    break;
                }
            };
        }
        let covered = open.covered.get(column).is_some_and(|to| *to >= row);
        let first = |m: &Area| m.0 == row && m.1 == column;
        if covered && !open.merged.last().is_some_and(first) {
            // What lies under another cell is seen by nobody.
            if !matches!(value, Value::Empty | Value::Text("")) {
                return Err(Wrong::Covered);
            }
        }
        let Some(place) = open.places.get_mut(column) else {
            return Err(Wrong::Columns);
        };
        let to = (&mut open.links, &mut open.adds);
        self.cell(place, column, digits, value, Some(&how), open.held, to)
    }

    /// Writes what stands before the rows, now that it is known how wide the columns are, and the rows that waited for it.
    fn release(&mut self, open: &mut Open) -> Result<(), Error> {
        open.held = false;
        let options = &open.options;
        let mut head = format!("{HEAD}<worksheet xmlns=\"{MAIN}\" xmlns:r=\"{OFFICE}\">");
        let print = &options.print;
        if print.one_wide || options.summary_above {
            head.push_str("<sheetPr>");
            if options.summary_above {
                head.push_str("<outlinePr summaryBelow=\"0\"/>");
            }
            if print.one_wide {
                head.push_str("<pageSetUpPr fitToPage=\"1\"/>");
            }
            head.push_str("</sheetPr>");
        }
        head.push_str("<sheetViews><sheetView workbookViewId=\"0\"");
        if options.right_to_left {
            head.push_str(" rightToLeft=\"1\"");
        }
        let sheet = self.names.len() - 1;
        if self.seen == Some(sheet) {
            head.push_str(" tabSelected=\"1\"");
        }
        let down = if options.freeze { open.head } else { 0 };
        let across = options.freeze_columns.min(COLUMNS - 1);
        if down > 0 || across > 0 {
            head.push_str("><pane");
            for (name, n) in [("xSplit", across), ("ySplit", down as usize)] {
                if n > 0 {
                    head.push_str(&format!(" {name}=\"{n}\""));
                }
            }
            let part = match (across, down) {
                (0, _) => "bottomLeft",
                (_, 0) => "topRight",
                _ => "bottomRight",
            };
            head.push_str(&format!(
                " topLeftCell=\"{}{}\" activePane=\"{part}\" state=\"frozen\"/><selection pane=\"{part}\"/></sheetView>",
                letters(across),
                down + 1
            ));
        } else {
            head.push_str("/>");
        }
        head.push_str("</sheetViews>");
        let deep = open
            .places
            .iter()
            .map(|p| p.column.level)
            .max()
            .unwrap_or(0);
        if deep > 0 || open.level > 0 {
            head.push_str("<sheetFormatPr defaultRowHeight=\"15\"");
            for (name, n) in [("Row", open.level), ("Col", deep)] {
                if n > 0 {
                    head.push_str(&format!(" outlineLevel{name}=\"{n}\""));
                }
            }
            head.push_str("/>");
        }
        if !open.places.is_empty() {
            head.push_str("<cols>");
            for (n, place) in open.places.iter_mut().enumerate() {
                let n = n + 1;
                let column = &place.column;
                // Room for the arrow of the filter, and for a sum that is longer than what it is of.
                let more = if column.total.is_some() { 6.0 } else { 3.0 };
                let wide = (place.widest as f64 + more).clamp(8.0, 60.0);
                let wide = *place.column.width.get_or_insert(wide);
                let column = &place.column;
                head.push_str(&format!(
                    "<col min=\"{n}\" max=\"{n}\" width=\"{wide}\" customWidth=\"1\""
                ));
                if column.style != Style::default() || column.input || column.decimals.is_some() {
                    let sort = if column.decimals.is_some() {
                        Sort::Number
                    } else {
                        Sort::Text
                    };
                    let mut style = look(column, sort, false);
                    if style.format.is_none() {
                        style.format.clone_from(&column.style.format);
                    }
                    let style = self
                        .looks
                        .of(Look {
                            style,
                            open: column.input,
                        })
                        .map_err(|wrong| Error::BadValue {
                            row: 0,
                            column: n - 1,
                            wrong,
                        })?;
                    head.push_str(&format!(" style=\"{style}\""));
                }
                if column.hidden {
                    head.push_str(" hidden=\"1\"");
                }
                if column.level > 0 {
                    head.push_str(&format!(" outlineLevel=\"{}\"", column.level));
                }
                head.push_str("/>");
            }
            head.push_str("</cols>");
        }
        head.push_str("<sheetData>");
        self.zip.write(head.as_bytes())?;
        self.zip.write(&self.text)?;
        self.text.clear();
        self.text.shrink_to(FULL * 2);
        Ok(())
    }

    #[allow(clippy::too_many_arguments, reason = "a cell is written in one go")]
    fn cell(
        &mut self,
        place: &mut Place,
        column: usize,
        row: &[u8],
        value: Value<'_>,
        how: Option<&How<'_>>,
        held: bool,
        to: Beside<'_>,
    ) -> Result<(), Wrong> {
        let (links, adds) = to;
        let plain = how.is_none_or(|h| h.row.is_none() && h.own.is_none() && !h.middle);
        let formula = how.and_then(|h| h.formula.as_deref());
        let sort = match value {
            Value::Empty | Value::Text("") if plain && formula.is_none() => return Ok(()),
            Value::Empty | Value::Text(_) => Sort::Text,
            Value::Bool(_) => Sort::Bool,
            Value::Link(_, to) => {
                if leads(to) && links.len() < LINKS {
                    Sort::Link
                } else {
                    Sort::Text
                }
            }
            Value::Number(s) if !number::is_decimal(s) => return Err(Wrong::Number),
            Value::Number(s) if !number::fits(s) => Sort::Text,
            Value::Int(n) if !number::fits_whole(n) => Sort::Text,
            Value::Number(_) | Value::Int(_) => Sort::Number,
            Value::Money(amount, currency) => {
                number::decimals(currency).ok_or(Wrong::Currency)?;
                if !number::fits_whole(amount) {
                    Sort::Text
                } else {
                    Sort::Money(currency.as_bytes().try_into().unwrap_or_default())
                }
            }
            Value::Date(day) if date::number(day).is_none() => Sort::Text,
            Value::DateTime(at) if date::number(at.date()).is_none() => Sort::Text,
            Value::Date(_) => Sort::Date,
            Value::DateTime(_) => Sort::DateTime,
            Value::Time(_) => Sort::Time,
            Value::Duration(_) => Sort::Duration,
            Value::Formula(..)
            | Value::Picture(_)
            | Value::Styled(..)
            | Value::Noted(..)
            | Value::Over(..) => return Ok(()),
        };
        let found = place.looks.iter().find(|(s, _)| *s == sort);
        let mut style = if let Some((_, style)) = found {
            *style
        } else {
            let style = look(&place.column, sort, self.options.local_dates);
            let style = self.look(style, place.column.input)?;
            place.looks.push((sort, style));
            style
        };
        if let Some(how) = how.filter(|_| !plain) {
            let mut own = look(&place.column, sort, self.options.local_dates);
            for over in [how.row, how.own].into_iter().flatten() {
                own = over.over(&own);
            }
            own.middle |= how.middle;
            style = self.look(own, place.column.input)?;
        }
        let totals = place.column.total.is_some();
        let out = &mut self.text;
        if sort == Sort::Text || sort == Sort::Link {
            let kept;
            let text = match value {
                Value::Text(s) | Value::Number(s) => s,
                Value::Link(s, to) => {
                    if sort == Sort::Link {
                        let row = std::str::from_utf8(row).unwrap_or_default();
                        links.push((format!("{}{row}", place.letters), to.to_owned()));
                    }
                    s
                }
                Value::Int(n) => {
                    kept = n.to_string();
                    &kept
                }
                Value::Money(amount, currency) => {
                    let mut text = Vec::new();
                    number::scaled(amount, number::decimals(currency).unwrap_or(2), &mut text);
                    kept = String::from_utf8(text).unwrap_or_default();
                    &kept
                }
                Value::Date(day) => {
                    kept = day.to_string();
                    &kept
                }
                Value::DateTime(at) => {
                    kept = at.to_string();
                    &kept
                }
                Value::Empty
                | Value::Bool(_)
                | Value::Time(_)
                | Value::Duration(_)
                | Value::Formula(..)
                | Value::Picture(_)
                | Value::Styled(..)
                | Value::Noted(..)
                | Value::Over(..) => "",
            };
            if held {
                place.widest = place.widest.max(wide(text));
            }
            if totals && !text.is_empty() {
                let words = matches!(value, Value::Text(_) | Value::Link(..));
                if !words && place.column.total != Some(Total::Count) {
                    return Err(Wrong::Total);
                }
                adds.push((column, number::Add::Other));
            }
            if let Some(formula) = formula {
                if text.len() > TEXT && text.encode_utf16().count() > TEXT {
                    return Err(Wrong::Long);
                }
                open_cell(out, &place.letters, row, style);
                out.extend_from_slice(if text.is_empty() {
                    b"><f>"
                } else {
                    b" t=\"str\"><f>"
                });
                characters(formula, out);
                out.extend_from_slice(b"</f>");
                if !text.is_empty() {
                    out.extend_from_slice(b"<v>");
                    characters(text, out);
                    out.extend_from_slice(b"</v>");
                }
                out.extend_from_slice(b"</c>");
                return Ok(());
            }
            if text.is_empty() {
                open_cell(out, &place.letters, row, style);
                out.extend_from_slice(b"/>");
                return Ok(());
            }
            return text_cell(out, &place.letters, row, style, text);
        }
        open_cell(out, &place.letters, row, style);
        if sort == Sort::Bool {
            out.extend_from_slice(b" t=\"b\"");
        }
        out.push(b'>');
        if let Some(formula) = formula {
            out.extend_from_slice(b"<f>");
            characters(formula, out);
            out.extend_from_slice(b"</f>");
        }
        out.extend_from_slice(b"<v>");
        let from = out.len();
        // Writing into a Vec never fails.
        let day = |at: DateTime| {
            date::number(at.date()).unwrap_or(0) as f64
                + date::millis(at.time()) as f64 / 86_400_000.0
        };
        let mut shown = 0;
        let mut currency = None;
        let _ = match value {
            Value::Bool(yes) => {
                out.push(b'0' + u8::from(yes));
                Ok(())
            }
            Value::Number(s) => out.write_all(s.as_bytes()),
            Value::Int(n) => {
                number::int(n, out);
                Ok(())
            }
            Value::Money(amount, of) => {
                number::scaled(amount, number::decimals(of).unwrap_or(2), out);
                shown = if place.column.currency { 4 } else { 0 };
                currency = of.as_bytes().try_into().ok();
                Ok(())
            }
            Value::Date(d) => {
                shown = 5;
                number::int(date::number(d).unwrap_or(0), out);
                Ok(())
            }
            Value::DateTime(at) => {
                shown = 2;
                write!(out, "{}", day(at))
            }
            Value::Time(at) => write!(out, "{}", date::millis(at) as f64 / 86_400_000.0),
            Value::Duration(long) => write!(out, "{}", long.as_millis() as f64 / 86_400_000.0),
            Value::Empty
            | Value::Text(_)
            | Value::Link(..)
            | Value::Formula(..)
            | Value::Picture(_)
            | Value::Styled(..)
            | Value::Noted(..)
            | Value::Over(..) => Ok(()),
        };
        if held {
            // Separators between the thousands, one for three digits.
            let long = (out.len() - from).min(20);
            place.widest = place.widest.max(long + long / 4 + shown);
        }
        if totals {
            let text = out.get(from..).unwrap_or_default();
            let mixed = place.tally.currency.is_some_and(|c| Some(c) != currency);
            if mixed && currency.is_some() && place.column.total != Some(Total::Count) {
                return Err(Wrong::Currency);
            }
            adds.push((
                column,
                if sort == Sort::Bool {
                    number::Add::Other
                } else {
                    number::Add::Number(
                        std::str::from_utf8(text).unwrap_or_default().into(),
                        currency,
                    )
                },
            ));
        }
        out.extend_from_slice(b"</v></c>");
        Ok(())
    }

    /// Writes the row of totals; gives their formulas, if there is one.
    fn totals(&mut self, open: &mut Open) -> Result<Option<Vec<String>>, Error> {
        if open.places.iter().all(|p| p.column.total.is_none()) {
            return Ok(None);
        }
        let mut formulas = Vec::new();
        let (first, last) = (open.head + 1, open.rows);
        let row = open.rows + 1;
        let digits = row.to_string();
        let table = open.options.table.then_some(self.counts.tables + 1);
        let above = Style {
            bold: true,
            border: Some(Border::Above),
            ..Style::default()
        };
        let mut label = Some(open.options.total.clone()).filter(|l| !l.is_empty());
        let _ = write!(self.text, "<row r=\"{row}\">");
        for (column, place) in open.places.iter().enumerate() {
            let bad = |wrong| Error::BadValue {
                row: row.into(),
                column,
                wrong,
            };
            let Some(total) = place.column.total else {
                let style = self.look(above.clone(), false).map_err(bad)?;
                match label.take() {
                    Some(label) => text_cell(
                        &mut self.text,
                        &place.letters,
                        digits.as_bytes(),
                        style,
                        &label,
                    )
                    .map_err(bad)?,
                    None => {
                        open_cell(&mut self.text, &place.letters, digits.as_bytes(), style);
                        self.text.extend_from_slice(b"/>");
                    }
                }
                continue;
            };
            let sort = place
                .looks
                .iter()
                .map(|(sort, _)| *sort)
                .find(|s| !matches!(s, Sort::Text | Sort::Link | Sort::Bool))
                .filter(|_| total != Total::Count)
                .unwrap_or(Sort::Text);
            let style = above.over(&look(&place.column, sort, self.options.local_dates));
            let style = self.look(style, false).map_err(bad)?;
            open_cell(&mut self.text, &place.letters, digits.as_bytes(), style);
            self.text.push(b'>');
            if last >= first {
                self.formulas = true;
                let of = match table {
                    Some(n) => {
                        let mut name = String::new();
                        for c in place.column.name.chars() {
                            if matches!(c, '[' | ']' | '#' | '\'' | '@') {
                                name.push('\'');
                            }
                            name.push(c);
                        }
                        format!("Table{n}[{name}]")
                    }
                    None => format!("{0}{first}:{0}{last}", place.letters),
                };
                let formula = format!("SUBTOTAL({},{of})", total.function());
                self.text.extend_from_slice(b"<f>");
                characters(&formula, &mut self.text);
                self.text.extend_from_slice(b"</f>");
                formulas.push(formula);
            } else {
                formulas.push(String::new());
            }
            if let Some(value) = place.tally.of(total) {
                let _ = write!(self.text, "<v>{value}</v>");
            }
            self.text.extend_from_slice(b"</c>");
        }
        self.text.extend_from_slice(b"</row>");
        open.rows = row;
        Ok(Some(formulas))
    }

    /// Ends the sheet that is open.
    fn close(&mut self) -> Result<(), Error> {
        let Some(mut open) = self.open.take() else {
            return Ok(());
        };
        let end = open.rows;
        let totals = self.totals(&mut open)?;
        if open.held {
            self.release(&mut open)?;
        }
        let sheet = self.names.len() - 1;
        let options = &open.options;
        self.text.extend_from_slice(b"</sheetData>");
        if options.protect {
            self.text.extend_from_slice(b"<sheetProtection");
            if let Some(password) = &options.password {
                let _ = write!(self.text, " password=\"{:04X}\"", hashed(password));
            }
            self.text.extend_from_slice(
                b" sheet=\"1\" objects=\"1\" scenarios=\"1\" formatColumns=\"0\" formatRows=\"0\" sort=\"0\" autoFilter=\"0\"/>",
            );
        }
        let width = open.places.len();
        let last = letters(width.saturating_sub(1));
        let head = open.head;
        // A table has filters of its own.
        if options.filter && head > 0 && !options.table {
            let _ = write!(self.text, "<autoFilter ref=\"A{head}:{last}{end}\"/>");
        }
        if !open.merged.is_empty() {
            let _ = write!(self.text, "<mergeCells count=\"{}\">", open.merged.len());
            for (top, left, bottom, right) in &open.merged {
                let _ = write!(
                    self.text,
                    "<mergeCell ref=\"{}{top}:{}{bottom}\"/>",
                    letters(*left),
                    letters(*right)
                );
            }
            self.text.extend_from_slice(b"</mergeCells>");
        }
        if width > 0 {
            let mut at = open.choices;
            let places = open.places.iter().map(|p| {
                let many = p.column.choices.len();
                let of = letters(at);
                at += usize::from(many > 0);
                (many > 0).then(|| format!("{CHOICES}!${of}$1:${of}${many}"))
            });
            let places: Vec<Option<String>> = places.collect();
            let columns: Vec<&Column> = open.places.iter().map(|p| &p.column).collect();
            // Rules go on below the last row, for people who add to it.
            let to = if totals.is_some() {
                end.max(head + 1)
            } else {
                ROWS
            };
            let rows = (head + 1, to);
            standing(options, &columns, rows, &mut self.looks, &mut self.text)
                .and_then(|()| typing(&columns, rows, &places, &mut self.text))
                .map_err(|(column, wrong)| Error::BadValue {
                    row: head.into(),
                    column,
                    wrong,
                })?;
        }
        let mut relations = String::new();
        let mut related = 0;
        let mut relate = |kind: &str, target: &str| {
            related += 1;
            relations.push_str(&format!(
                "<Relationship Id=\"rId{related}\" Type=\"{OFFICE}/{kind}\" Target=\"{target}\"{}/>",
                if kind == "hyperlink" {
                    " TargetMode=\"External\""
                } else {
                    ""
                }
            ));
            format!("rId{related}")
        };
        if !open.links.is_empty() {
            self.text.extend_from_slice(b"<hyperlinks>");
            for (cell, to) in &open.links {
                let mut target = Vec::new();
                escape(to, &mut target);
                let id = relate(
                    "hyperlink",
                    std::str::from_utf8(&target).unwrap_or_default(),
                );
                let _ = write!(self.text, "<hyperlink ref=\"{cell}\" r:id=\"{id}\"/>");
            }
            self.text.extend_from_slice(b"</hyperlinks>");
        }
        paper(options, &mut self.text);
        let number = self.names.len();
        let mut parts: Vec<(String, Vec<u8>, String)> = Vec::new();
        if !open.shown.is_empty() || !options.charts.is_empty() {
            self.counts.drawings += 1;
            let n = self.counts.drawings;
            let id = relate("drawing", &format!("../drawings/drawing{n}.xml"));
            let _ = write!(self.text, "<drawing r:id=\"{id}\"/>");
            parts.push((
                format!("xl/drawings/drawing{n}.xml"),
                Vec::new(),
                format!("{DRAWN}.drawing+xml"),
            ));
        }
        if !open.notes.is_empty() {
            self.counts.notes += 1;
            let n = self.counts.notes;
            open.notes.sort_by_key(|(row, column, _)| (*row, *column));
            let (boxes, blocks) = behind::boxes(self.counts.blocks + 1, &open.notes);
            self.counts.blocks += blocks;
            let id = relate("vmlDrawing", &format!("../drawings/notes{n}.vml"));
            relate("comments", &format!("../comments{n}.xml"));
            let _ = write!(self.text, "<legacyDrawing r:id=\"{id}\"/>");
            parts.push((format!("xl/drawings/notes{n}.vml"), boxes, String::new()));
            parts.push((
                format!("xl/comments{n}.xml"),
                behind::comments(&open.notes),
                format!("{SHEET}.comments+xml"),
            ));
        }
        if options.table && head > 0 {
            self.counts.tables += 1;
            let n = self.counts.tables;
            let id = relate("table", &format!("../tables/table{n}.xml"));
            let _ = write!(
                self.text,
                "<tableParts count=\"1\"><tablePart r:id=\"{id}\"/></tableParts>"
            );
            let mut label =
                Some(options.total.clone()).filter(|l| !l.is_empty() && totals.is_some());
            let mut formulas = totals.iter().flatten();
            let columns: Vec<TableColumn> = open
                .places
                .iter()
                .map(|p| TableColumn {
                    name: p.column.name.clone(),
                    total: p.column.total.and_then(|_| formulas.next().cloned()),
                    label: p.column.total.map_or_else(|| label.take(), |_| None),
                })
                .collect();
            // A table without a row is none.
            let area = (head, end.max(head + 1));
            parts.push((
                format!("xl/tables/table{n}.xml"),
                behind::table(n, area, &columns, totals.is_some() && end > head),
                format!("{SHEET}.table+xml"),
            ));
        }
        self.text.extend_from_slice(b"</worksheet>");
        self.zip.write(&self.text)?;
        self.text.clear();
        self.zip.end()?;
        if !relations.is_empty() {
            let part = format!("xl/worksheets/_rels/sheet{number}.xml.rels");
            self.zip.part(&part, &related_parts(&relations))?;
        }
        for (part, bytes, what) in parts {
            if !what.is_empty() {
                self.is(&part, &what);
            }
            let bytes = if bytes.is_empty() {
                self.drawing(&open, (head, end))?
            } else {
                bytes
            };
            self.zip.part(&part, &bytes)?;
        }
        if options.print.repeat && head > 0 {
            let mut name = Vec::new();
            escape(&options.name.replace('\'', "''"), &mut name);
            let name = String::from_utf8(name).unwrap_or_default();
            let from = head - u32::from(open.places.iter().any(|p| p.column.under.is_some()));
            self.defined.push_str(&format!(
                "<definedName name=\"_xlnm.Print_Titles\" localSheetId=\"{sheet}\">'{name}'!${from}:${head}</definedName>"
            ));
        }
        Ok(())
    }

    /// Writes the pictures and charts of a sheet, and gives the part they lie in.
    fn drawing(&mut self, open: &Open, (head, end): (u32, u32)) -> Result<Vec<u8>, Error> {
        let mut relations = String::new();
        let mut all: Vec<(u32, usize, Lying)> = Vec::new();
        let mut related = 0;
        let mut relate = |kind: &str, target: String| {
            related += 1;
            relations.push_str(&format!(
                "<Relationship Id=\"rId{related}\" Type=\"{OFFICE}/{kind}\" Target=\"../{target}\"/>"
            ));
            format!("rId{related}")
        };
        let mut ids = Vec::new();
        for (bytes, picture) in &open.pictures {
            self.counts.pictures += 1;
            let file = format!(
                "media/image{}.{}",
                self.counts.pictures,
                picture.format.extension()
            );
            self.zip.stored(&format!("xl/{file}"), bytes)?;
            ids.push((relate("image", file), *picture));
        }
        for shown in &open.shown {
            let Some((id, picture)) = ids.get(shown.picture) else {
                continue;
            };
            let place = open.places.get(shown.column);
            let wide = place.and_then(|p| p.column.width).unwrap_or(8.0);
            // A digit of the usual letters is 7 pixels wide; a point is 4/3 of a pixel.
            let size = behind::within(*picture, wide * 7.0 + 5.0, shown.height * 4.0 / 3.0);
            let id = id.clone();
            all.push((shown.row, shown.column, Lying::Picture { id, size }));
        }
        let mut below = head.max(1);
        for chart in &open.options.charts {
            self.counts.charts += 1;
            let file = format!("charts/chart{}.xml", self.counts.charts);
            self.is(
                &format!("xl/{file}"),
                &format!("{DRAWN}.drawingml.chart+xml"),
            );
            let words = open.places.get(chart.labels).is_some_and(|p| {
                p.looks
                    .iter()
                    .any(|(s, _)| matches!(s, Sort::Text | Sort::Link))
            });
            let local = self.options.local_dates;
            let format = |column: usize| {
                let place = open.places.get(column)?;
                let (sort, _) = place.looks.first()?;
                look(&place.column, *sort, local).format
            };
            let values = chart.values.first().copied().unwrap_or(0);
            let range = Range {
                formats: [chart.labels, values].map(|c| format(c).unwrap_or_default()),
                sheet: &open.options.name,
                head,
                rows: (head + 1, end.max(head + 1)),
                numbers: !words,
                named: head > 0,
            };
            self.zip
                .part(&format!("xl/{file}"), &behind::chart(chart, &range))?;
            let id = relate("chart", file);
            let (width, height) = chart.size.unwrap_or((640, 360));
            let pixels = |n: u32| n.clamp(1, 10_000) * behind::PIXEL;
            let size = (pixels(width), pixels(height));
            let (row, column) = chart.at.unwrap_or((below, open.places.len() + 1));
            if chart.at.is_none() {
                below += (f64::from(height.min(10_000)) / (HEIGHT * 4.0 / 3.0)) as u32 + 2;
            }
            let row = row.clamp(1, ROWS);
            all.push((row, column.min(COLUMNS - 1), Lying::Chart { id, size }));
        }
        let part = format!("xl/drawings/_rels/drawing{}.xml.rels", self.counts.drawings);
        self.zip.part(&part, &related_parts(&relations))?;
        Ok(behind::drawing(&all))
    }

    pub fn finish(mut self) -> Result<W, Error> {
        // A workbook of which nothing is seen cannot be opened.
        let seen = self.seen.ok_or(Error::NoSheet)?;
        self.close()?;
        if !self.choices.is_empty() {
            self.choices_sheet()?;
        }
        let mut book = format!(
            "{HEAD}<workbook xmlns=\"{MAIN}\" xmlns:r=\"{OFFICE}\"><bookViews><workbookView activeTab=\"{seen}\"/></bookViews><sheets>"
        )
        .into_bytes();
        let mut relations = String::new();
        for (n, (name, hidden)) in self.names.iter().enumerate() {
            let id = n + 1;
            book.extend_from_slice(b"<sheet name=\"");
            escape(name, &mut book);
            let hidden = if *hidden { " state=\"hidden\"" } else { "" };
            let _ = write!(book, "\" sheetId=\"{id}\"{hidden} r:id=\"rId{id}\"/>");
            relations.push_str(&format!("<Relationship Id=\"rId{id}\" Type=\"{OFFICE}/worksheet\" Target=\"worksheets/sheet{id}.xml\"/>"));
        }
        book.extend_from_slice(b"</sheets>");
        if !self.defined.is_empty() {
            let _ = write!(book, "<definedNames>{}</definedNames>", self.defined);
        }
        if self.formulas {
            book.extend_from_slice(b"<calcPr calcId=\"0\" fullCalcOnLoad=\"1\"/>");
        }
        book.extend_from_slice(b"</workbook>");
        let id = self.names.len() + 1;
        relations.push_str(&format!(
            "<Relationship Id=\"rId{id}\" Type=\"{OFFICE}/styles\" Target=\"styles.xml\"/>"
        ));
        self.zip.part("xl/workbook.xml", &book)?;
        self.zip
            .part("xl/_rels/workbook.xml.rels", &related_parts(&relations))?;
        self.zip.part("xl/styles.xml", &self.looks.written())?;
        self.is("xl/workbook.xml", &format!("{SHEET}.sheet.main+xml"));
        self.is("xl/styles.xml", &format!("{SHEET}.styles+xml"));
        let core = "application/vnd.openxmlformats-package.core-properties+xml";
        self.is("docProps/core.xml", core);
        let types = format!(
            "{HEAD}<Types xmlns=\"{PACKAGE}/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
             <Default Extension=\"xml\" ContentType=\"application/xml\"/><Default Extension=\"png\" ContentType=\"image/png\"/><Default Extension=\"jpeg\" ContentType=\"image/jpeg\"/>\
             <Default Extension=\"gif\" ContentType=\"image/gif\"/><Default Extension=\"vml\" ContentType=\"{DRAWN}.vmlDrawing\"/>{}</Types>",
            self.types
        );
        self.zip.part(crate::package::TYPES, types.as_bytes())?;
        self.zip.finish()
    }

    /// What people may choose from stands in a sheet nobody sees: in the rule itself there is room for 255 characters.
    fn choices_sheet(&mut self) -> Result<(), Error> {
        let lists = std::mem::take(&mut self.choices);
        let options = SheetOptions {
            freeze: false,
            filter: false,
            hidden: true,
            ..SheetOptions::from(CHOICES)
        };
        self.begin(options, lists.iter().map(|_| Column::new("")).collect())?;
        let most = lists.iter().map(Vec::len).max().unwrap_or(0);
        for n in 0..most {
            self.row(
                None,
                lists
                    .iter()
                    .map(|l| l.get(n).map_or(Value::Empty, |s| Value::Text(s))),
            )?;
        }
        self.close()
    }
}

/// Refuses what cannot be written before any row is, rather than behind the last.
fn check(options: &SheetOptions, columns: &[Column]) -> Result<(), Error> {
    let bad = |(column, wrong)| Error::BadValue {
        row: 0,
        column,
        wrong,
    };
    if options.titles.len() >= ROWS as usize - 4 {
        return Err(Error::TooLarge(Limit::Rows));
    }
    if options
        .header
        .format
        .as_deref()
        .is_some_and(|f| !formats(f))
    {
        return Err(bad((0, Wrong::Format)));
    }
    for (n, column) in columns.iter().enumerate() {
        if column.choices.len() > ROWS as usize {
            return Err(Error::TooLarge(Limit::Rows));
        }
        let long = |t: &String| t.len() > TEXT && t.encode_utf16().count() > TEXT;
        let format = column.style.format.as_deref();
        let size = column.width.is_some_and(|w| !(0.0..=255.0).contains(&w));
        for (is, wrong) in [
            (column.choices.iter().any(long), Wrong::Long),
            (format.is_some_and(|f| !formats(f)), Wrong::Format),
            (size, Wrong::Size),
        ] {
            if is {
                return Err(bad((n, wrong)));
            }
        }
    }
    let all: Vec<&Column> = columns.iter().collect();
    let (rows, none) = ((2, ROWS), &mut Vec::new());
    standing(options, &all, rows, &mut Looks::new(), none).map_err(bad)?;
    typing(&all, rows, &vec![None; all.len()], none).map_err(bad)?;
    let print = &options.print;
    if [&print.header, &print.footer]
        .iter()
        .any(|t| t.encode_utf16().count() > 255)
    {
        return Err(bad((0, Wrong::Long)));
    }
    for chart in &options.charts {
        let of = chart.values.iter().chain([&chart.labels]);
        if let Some(column) = of.copied().find(|c| *c >= columns.len()) {
            return Err(bad((column, Wrong::Columns)));
        }
    }
    Ok(())
}

/// Conditional formats of the rows and of each column.
fn standing(
    options: &SheetOptions,
    columns: &[&Column],
    rows: (u32, u32),
    looks: &mut Looks,
    out: &mut Vec<u8>,
) -> Result<(), (usize, Wrong)> {
    let last = letters(columns.len().saturating_sub(1));
    let mut at = 0;
    for (n, column) in columns.iter().enumerate() {
        let own = letters(n);
        for (when, style) in &column.when {
            rules::standing(when, style, (&own, &own), rows, &mut at, looks, out)
                .map_err(|wrong| (n, wrong))?;
        }
    }
    for (formula, style) in &options.when {
        let when = super::When::Formula(formula.clone());
        rules::standing(&when, style, ("A", &last), rows, &mut at, looks, out)
            .map_err(|wrong| (0, wrong))?;
    }
    for (n, column) in columns.iter().enumerate() {
        if let Some(shade) = column.shade {
            rules::shade(shade, &letters(n), rows, &mut at, out);
        }
    }
    Ok(())
}

/// What may be typed into the columns.
fn typing(
    columns: &[&Column],
    rows: (u32, u32),
    places: &[Option<String>],
    out: &mut Vec<u8>,
) -> Result<(), (usize, Wrong)> {
    let mut all = Vec::new();
    let mut count = 0;
    for (n, (column, place)) in columns.iter().zip(places).enumerate() {
        let one = rules::validation(column, &letters(n), rows, place.as_deref(), &mut all);
        count += usize::from(one.map_err(|wrong| (n, wrong))?);
    }
    if count > 0 {
        let _ = write!(out, "<dataValidations count=\"{count}\">");
        out.extend_from_slice(&all);
        out.extend_from_slice(b"</dataValidations>");
    }
    Ok(())
}

/// Makes a cell cover others. No two may lie over each other: Excel would call the file broken.
fn cover(
    open: &mut Open,
    (row, column): (u32, usize),
    rows: u32,
    columns: usize,
) -> Result<(), Wrong> {
    if rows == 1 && columns == 1 {
        return Ok(());
    }
    let width = open.places.len();
    let (right, bottom) = (column.saturating_add(columns), row.saturating_add(rows) - 1);
    if open.options.table || right > width || bottom > ROWS {
        return Err(Wrong::Covered);
    }
    if open.covered.is_empty() {
        open.covered = vec![0; width];
    }
    let covered = || column..right;
    if covered().any(|c| open.covered.get(c).is_some_and(|to| *to >= row)) {
        return Err(Wrong::Covered);
    }
    for c in covered() {
        if let Some(to) = open.covered.get_mut(c) {
            *to = bottom;
        }
    }
    open.merged.push((row, column, bottom, right - 1));
    Ok(())
}

impl Total {
    /// Its number for SUBTOTAL, which leaves out what a filter hides. Those from 101 on leave out rows hidden by hand as well, so that
    /// folding a group away would change the total.
    fn function(self) -> u8 {
        match self {
            Self::Sum => 9,
            Self::Average => 1,
            Self::Count => 3,
            Self::Least => 5,
            Self::Most => 4,
        }
    }
}

fn related_parts(relations: &str) -> Vec<u8> {
    format!("{HEAD}<Relationships xmlns=\"{PACKAGE}/relationships\">{relations}</Relationships>")
        .into_bytes()
}

fn paper(options: &SheetOptions, out: &mut Vec<u8>) {
    let print = &options.print;
    let paper = print.paper.map(|p| match p {
        Paper::Letter => 1,
        Paper::Legal => 5,
        Paper::A3 => 8,
        Paper::A4 => 9,
        Paper::A5 => 11,
    });
    if paper.is_some() || print.landscape || print.one_wide {
        out.extend_from_slice(b"<pageMargins left=\"0.5\" right=\"0.5\" top=\"0.75\" bottom=\"0.75\" header=\"0.3\" footer=\"0.3\"/><pageSetup");
        if let Some(paper) = paper {
            let _ = write!(out, " paperSize=\"{paper}\"");
        }
        if print.one_wide {
            out.extend_from_slice(b" fitToHeight=\"0\"");
        }
        if print.landscape {
            out.extend_from_slice(b" orientation=\"landscape\"");
        }
        out.extend_from_slice(b"/>");
    }
    if !print.header.is_empty() || !print.footer.is_empty() {
        out.extend_from_slice(b"<headerFooter>");
        for (name, text) in [("oddHeader", &print.header), ("oddFooter", &print.footer)] {
            if !text.is_empty() {
                let _ = write!(out, "<{name}>");
                characters(text, out);
                let _ = write!(out, "</{name}>");
            }
        }
        out.extend_from_slice(b"</headerFooter>");
    }
}

/// Whether a cell can lead there.
pub(crate) fn leads(to: &str) -> bool {
    let safe = ["http://", "https://", "mailto:"].iter().any(|s| {
        to.get(..s.len())
            .is_some_and(|begin| begin.eq_ignore_ascii_case(s))
    });
    safe && to.encode_utf16().count() <= 2079
}

/// The sixteen bits a sheet remembers of its password (ISO/IEC 29500-4 14.7.1).
fn hashed(password: &str) -> u16 {
    let letters: Vec<u16> = password.encode_utf16().take(255).collect();
    let bytes = letters
        .iter()
        .map(|c| if *c & 0xFF != 0 { *c & 0xFF } else { *c >> 8 });
    let turn = |hash: u16| ((hash >> 14) & 1) | ((hash << 1) & 0x7FFF);
    let hash = bytes.rev().fold(0, |hash, b| turn(hash) ^ b);
    turn(hash) ^ letters.len() as u16 ^ 0xCE4B
}

fn look(column: &Column, sort: Sort, local_dates: bool) -> Style {
    let thousands = |decimals: u8| {
        let point = if decimals > 0 { "." } else { "" };
        format!("#,##0{point}{}", "0".repeat(usize::from(decimals)))
    };
    let day = |own: &str, local: &str| Some(if local_dates { local } else { own }.to_owned());
    let usual = match sort {
        Sort::Text | Sort::Link | Sort::Bool => None,
        Sort::Number => column.decimals.map(thousands),
        Sort::Money(currency) => {
            let currency = std::str::from_utf8(&currency).unwrap_or_default();
            let format = thousands(number::decimals(currency).unwrap_or(2));
            Some(if column.currency {
                format!("{format} \"{currency}\"")
            } else {
                format
            })
        }
        Sort::Date => day("yyyy-mm-dd", "mm-dd-yy"),
        Sort::DateTime => day("yyyy-mm-dd hh:mm:ss", "m/d/yy h:mm"),
        Sort::Time => Some("hh:mm:ss".to_owned()),
        Sort::Duration => Some("[h]:mm:ss".to_owned()),
    };
    let own = column.style.format.clone();
    let mut style = Style {
        format: own
            .filter(|f| !matches!(sort, Sort::Text | Sort::Link) || *f == "@")
            .or(usual),
        ..column.style.clone()
    };
    if sort == Sort::Link {
        style.underline = true;
        style.color = style.color.or(Some(0x05_63C1));
    }
    style
}

fn core(options: &WorkbookOptions) -> Vec<u8> {
    let mut out = format!(
        "{HEAD}<cp:coreProperties xmlns:cp=\"{PACKAGE}/metadata/core-properties\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:dcterms=\"http://purl.org/dc/terms/\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">"
    )
    .into_bytes();
    for (name, text) in [("title", &options.title), ("creator", &options.creator)] {
        if let Some(text) = text {
            let _ = write!(out, "<dc:{name}>");
            escape(text, &mut out);
            let _ = write!(out, "</dc:{name}>");
        }
    }
    if let Some(at) = options.created {
        let at = at.strftime("%Y-%m-%dT%H:%M:%SZ");
        let _ = write!(
            out,
            "<dcterms:created xsi:type=\"dcterms:W3CDTF\">{at}</dcterms:created>"
        );
    }
    out.extend_from_slice(b"</cp:coreProperties>");
    out
}

/// The letters of a column, from 0.
pub(crate) fn letters(column: usize) -> String {
    let mut n = column + 1;
    let mut out = Vec::new();
    while n > 0 {
        n -= 1;
        out.push(char::from(b'A' + (n % 26) as u8));
        n /= 26;
    }
    out.iter().rev().collect()
}

/// The digits of a number, in the end of `to`.
fn decimal(mut n: u32, to: &mut [u8; 10]) -> &[u8] {
    let mut from = to.len();
    for b in to.iter_mut().rev() {
        *b = b'0' + (n % 10) as u8;
        n /= 10;
        from -= 1;
        if n == 0 {
            break;
        }
    }
    to.get(from..).unwrap_or_default()
}

fn open_cell(out: &mut Vec<u8>, letters: &str, row: &[u8], style: u32) {
    out.extend_from_slice(b"<c r=\"");
    out.extend_from_slice(letters.as_bytes());
    out.extend_from_slice(row);
    out.push(b'"');
    if style > 0 {
        out.extend_from_slice(b" s=\"");
        out.extend_from_slice(decimal(style, &mut [0; 10]));
        out.push(b'"');
    }
}

fn text_cell(
    out: &mut Vec<u8>,
    letters: &str,
    row: &[u8],
    style: u32,
    text: &str,
) -> Result<(), Wrong> {
    if text.len() > TEXT && text.encode_utf16().count() > TEXT {
        return Err(Wrong::Long);
    }
    open_cell(out, letters, row, style);
    out.extend_from_slice(b" t=\"inlineStr\"><is><t");
    let space = |b: Option<&u8>| b.is_some_and(u8::is_ascii_whitespace);
    if space(text.as_bytes().first()) || space(text.as_bytes().last()) {
        out.extend_from_slice(b" xml:space=\"preserve\"");
    }
    out.push(b'>');
    characters(text, out);
    out.extend_from_slice(b"</t></is></c>");
    Ok(())
}

/// The text of a cell: characters XML cannot hold are written _x0008_, and what looks like that is written _x005F_x0008_.
pub(crate) fn characters(text: &str, out: &mut Vec<u8>) {
    let bytes = text.as_bytes();
    let mut from = 0;
    for (i, b) in bytes.iter().enumerate() {
        let kept: &[u8] = match b {
            b'&' => b"&amp;",
            b'<' => b"&lt;",
            b'>' => b"&gt;",
            b'\t'
            | b'\n'
            | 0x20..=0x25
            | 0x27..=0x3B
            | 0x3D
            | 0x3F..=0x5E
            | 0x60..=0xEE
            | 0xF0.. => continue,
            b'_' => {
                let code = bytes.get(i + 2..i + 6).unwrap_or_default();
                if bytes.get(i + 1) != Some(&b'x')
                    || bytes.get(i + 6) != Some(&b'_')
                    || !code.iter().all(u8::is_ascii_hexdigit)
                {
                    continue;
                }
                b"_x005F_"
            }
            // U+FFFE and U+FFFF, the only two of three bytes that are not allowed.
            0xEF => {
                match bytes.get(i..i + 3) {
                    Some(b"\xEF\xBF\xBE") => out_of(out, bytes, from, i, b"_xFFFE_"),
                    Some(b"\xEF\xBF\xBF") => out_of(out, bytes, from, i, b"_xFFFF_"),
                    _ => continue,
                }
                from = i + 3;
                continue;
            }
            0x00..=0x1F => {
                out.extend_from_slice(bytes.get(from..i).unwrap_or_default());
                let _ = write!(out, "_x{b:04X}_"); // Writing into a Vec never fails.
                from = i + 1;
                continue;
            }
        };
        out_of(out, bytes, from, i, kept);
        from = i + 1;
    }
    out.extend_from_slice(bytes.get(from..).unwrap_or_default());
}

fn out_of(out: &mut Vec<u8>, bytes: &[u8], from: usize, to: usize, kept: &[u8]) {
    out.extend_from_slice(bytes.get(from..to).unwrap_or_default());
    out.extend_from_slice(kept);
}

/// How many digits wide the widest line of a text is: letters of East Asia take two.
pub(crate) fn wide(text: &str) -> usize {
    let line = |s: &str| {
        s.chars()
            .take(100)
            .map(|c| 1 + usize::from(matches!(c, '\u{1100}'..='\u{115F}' | '\u{2E80}'..='\u{A4CF}' | '\u{AC00}'..='\u{D7A3}' | '\u{F900}'..='\u{FAFF}' | '\u{FE30}'..='\u{FE6F}' | '\u{FF00}'..='\u{FF60}' | '\u{FFE0}'..='\u{FFE6}' | '\u{1F300}'..='\u{1FAFF}' | '\u{20000}'..='\u{3FFFD}')))
            .sum()
    };
    text.lines().map(line).max().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_have_letters() {
        for (n, is) in [
            (0, "A"),
            (25, "Z"),
            (26, "AA"),
            (701, "ZZ"),
            (702, "AAA"),
            (16_383, "XFD"),
        ] {
            assert_eq!(letters(n), is);
        }
        assert_eq!(decimal(0, &mut [0; 10]), b"0");
        assert_eq!(decimal(1_048_576, &mut [0; 10]), b"1048576");
        assert_eq!(decimal(u32::MAX, &mut [0; 10]), b"4294967295");
    }

    #[test]
    fn a_text_keeps_every_character() {
        for (text, kept) in [
            ("a<b>&c", "a&lt;b&gt;&amp;c"),
            ("\u{8}\r\n\t", "_x0008__x000D_\n\t"),
            ("_x0041_", "_x005F_x0041_"),
            ("_x00", "_x00"),
            ("中文\u{FFFF}，ﬁ", "中文_xFFFF_，ﬁ"),
        ] {
            let mut out = Vec::new();
            characters(text, &mut out);
            assert_eq!(String::from_utf8(out).unwrap(), kept);
        }
        assert_eq!(wide("ab\n中文字"), 6);
    }
}
