use std::collections::HashMap;
use std::io::Write;

use super::data::{Data, Found, Scope};
use super::mark::{self, Act};
use super::marks::{Fault, Marks, Place};
use super::rows::{self, Block, Laid};
use super::word::DRAWING;
use super::{FULL, Render, blip};
use crate::date::{self, Shows};
use crate::error::{Error, Limit, Wrong};
use crate::formula::{self, Area, Bit, Sums};
use crate::number;
use crate::picture::Size;
use crate::read::letters as column_of;
use crate::tree::{Piece as Token, Span, Tree, Walk, What, quoted, tag};
use crate::write::{ROWS, TEXT, Value, characters, letters};
use crate::xml::{self, digits};
use crate::zip;

/// One step of writing rows.
#[derive(Clone, Copy, Debug)]
enum Piece {
    Bytes(Span),
    /// The number the row has now.
    Row,
    Formula(u32),
    /// The cells an array formula is for.
    Array(u32),
    Fill(u32),
}

#[derive(Clone, Copy, Debug)]
struct Row {
    number: u32,
    from: u32,
    to: u32,
}

/// Text of one look.
#[derive(Clone, Debug, Default)]
struct Run {
    props: Vec<u8>,
    text: String,
}

#[derive(Clone, Debug)]
enum Item {
    Text(u32, String),
    Mark(u32, u32),
    /// Up to the item behind it, within one cell.
    Section(u32, u32),
}

/// A cell with marks.
#[derive(Clone, Debug)]
struct Fill {
    row: u32,
    column: usize,
    /// Its other attributes, with a space before each.
    rest: Span,
    style: u32,
    runs: Vec<Vec<u8>>,
    items: Vec<Item>,
    /// For a picture.
    room: Size,
    /// What shows days where the cell does not say how: for days, days with a time, times, hours.
    dated: Option<u32>,
}

/// A sheet, ready to be filled in.
#[derive(Clone, Debug)]
pub(crate) struct Sheet {
    pub part: String,
    name: String,
    bytes: Vec<u8>,
    head: Span,
    rows: Vec<Row>,
    pieces: Vec<Piece>,
    formulas: Vec<(Vec<Bit>, Option<Area>)>,
    fills: Vec<Fill>,
    block: Block,
    /// What stands behind the rows.
    tail: Tree,
    margins: Vec<(u32, Vec<Stretch>)>,
    prefix: String,
    /// Whether it gets any.
    pub pictured: bool,
    /// The part with its pictures, and whether it is there already.
    pub drawing: Option<(String, bool)>,
}

/// A stretch of a header or footer.
#[derive(Clone, Debug)]
enum Stretch {
    Text(String),
    Mark(u32),
}

/// A part that follows rows that move.
#[derive(Clone, Debug)]
pub(crate) struct Follower {
    pub part: String,
    kind: Follows,
    sheet: Option<usize>,
    tree: Tree,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Follows {
    Workbook,
    Table,
    Comments,
    Drawing,
    Chart,
    Pivot,
}

/// Old drawings are not always XML: they are read as text.
#[derive(Clone, Debug)]
pub(crate) struct Shapes {
    sheet: usize,
    text: String,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Book {
    pub sheets: Vec<Sheet>,
    pub followers: Vec<Follower>,
    pub shapes: Vec<Shapes>,
    from_1904: bool,
}

/// A picture that was put into a sheet.
pub(crate) struct Anchor {
    column: usize,
    row: u32,
    id: String,
    size: (u32, u32),
}

/// A part of a workbook as it comes.
pub(crate) struct Raw {
    pub part: String,
    pub name: String,
    pub bytes: Vec<u8>,
    /// Its tables, and the part with its drawing if it has one.
    pub tables: Vec<Tree>,
    pub drawing: Option<String>,
}

/// The broken part.
pub(crate) type Broken = String;

/// The texts all sheets share, as far as they have marks.
pub(crate) fn texts(bytes: Vec<u8>) -> Option<HashMap<u32, Tree>> {
    let mut all = HashMap::new();
    let mut walk = Walk::default();
    let mut n = 0;
    let mut from = 0;
    std::str::from_utf8(&bytes).ok()?;
    loop {
        let start = walk.at;
        match walk.next(&bytes)? {
            Token::End => return Some(all),
            Token::Tag(span) => {
                let t = tag(&bytes, span);
                if t.local() != b"si" {
                    continue;
                }
                if !t.closes() && !t.empty() {
                    from = walk.at;
                    continue;
                }
                if t.closes() {
                    let inside = bytes.get(from..start)?;
                    if memchr::memchr(b'{', inside).is_some() {
                        let tree = Tree::parse(inside.to_vec())?;
                        if runs(&tree)?
                            .iter()
                            .map(|r| r.text.as_str())
                            .collect::<String>()
                            .contains("{{")
                        {
                            all.insert(n, tree);
                        }
                    }
                }
                n += 1;
            }
            Token::Text(_) | Token::Raw(_) | Token::Other(_) => {}
        }
    }
}

fn runs(tree: &Tree) -> Option<Vec<Run>> {
    let mut all = Vec::new();
    for id in tree.elements(0) {
        match tree.local(id) {
            b"t" => all.push(Run {
                props: Vec::new(),
                text: tree.text(id)?,
            }),
            b"r" => {
                let mut run = Run::default();
                for kid in tree.elements(id) {
                    match tree.local(kid) {
                        b"rPr" => run.props = tree.span(kid).of(&tree.bytes).to_vec(),
                        b"t" => run.text = tree.text(kid)?,
                        _ => {}
                    }
                }
                all.push(run);
            }
            _ => {}
        }
    }
    Some(all)
}

/// A cell as it stands in a sheet.
#[derive(Clone, Copy, Debug, Default)]
struct Cell {
    column: usize,
    tag: Span,
    /// All behind its tag, without the tag that closes it.
    inside: Span,
    /// The tag of its formula, and its text.
    formula: Option<(Span, Span)>,
    value: Option<Span>,
    inline: Option<Span>,
}

#[derive(Debug, Default)]
struct Line {
    number: u32,
    tag: Span,
    span: Span,
    cells: Vec<Cell>,
}

/// Goes through the rows of a sheet one by one.
struct Lines {
    walk: Walk,
    last: u32,
}

impl Lines {
    /// False behind the last row.
    fn next(&mut self, bytes: &[u8], line: &mut Line) -> Option<bool> {
        line.cells.clear();
        loop {
            match self.walk.next(bytes)? {
                Token::Tag(span) => {
                    let t = tag(bytes, span);
                    if t.local() == b"sheetData" {
                        return Some(false);
                    }
                    if t.local() != b"row" {
                        continue;
                    }
                    let number = match t.get(b"r") {
                        Some(r) => digits(r)?,
                        None => self.last + 1,
                    };
                    if number <= self.last || number > ROWS {
                        return None;
                    }
                    self.last = number;
                    line.number = number;
                    line.tag = span;
                    if !t.empty() {
                        self.cells(bytes, line)?;
                    }
                    line.span = Span::new(span.range().start, self.walk.at);
                    return Some(true);
                }
                Token::End => return None,
                Token::Text(_) | Token::Raw(_) | Token::Other(_) => {}
            }
        }
    }

    fn cells(&mut self, bytes: &[u8], line: &mut Line) -> Option<()> {
        let mut next = 0;
        loop {
            let Token::Tag(span) = self.walk.next(bytes)? else {
                if self.walk.at >= bytes.len() {
                    return None;
                }
                continue;
            };
            let t = tag(bytes, span);
            match (t.local(), t.closes()) {
                (b"row", true) => return Some(()),
                (b"c", false) => {
                    let mut cell = Cell {
                        column: next,
                        tag: span,
                        ..Cell::default()
                    };
                    if let Some(r) = t.get(b"r") {
                        cell.column = column_of(r)?.0;
                    }
                    next = cell.column + 1;
                    let from = self.walk.at;
                    cell.inside = Span::new(from, from);
                    if !t.empty() {
                        self.cell(bytes, &mut cell)?;
                    }
                    line.cells.push(cell);
                }
                _ => {}
            }
        }
    }

    fn cell(&mut self, bytes: &[u8], cell: &mut Cell) -> Option<()> {
        let mut open: Option<(Span, usize)> = None;
        loop {
            let at = self.walk.at;
            let Token::Tag(span) = self.walk.next(bytes)? else {
                if self.walk.at >= bytes.len() {
                    return None;
                }
                continue;
            };
            let t = tag(bytes, span);
            match (t.local(), t.closes()) {
                (b"c", true) => {
                    cell.inside.to = at as u32;
                    return Some(());
                }
                (b"f", false) if t.empty() => cell.formula = Some((span, Span::default())),
                (b"f" | b"v" | b"is", false) if !t.empty() && open.is_none() => {
                    open = Some((span, self.walk.at));
                }
                (name @ (b"f" | b"v" | b"is"), true) => {
                    let (first, from) = open.take()?;
                    let inside = Span::new(from, at);
                    match name {
                        b"f" => cell.formula = Some((first, inside)),
                        b"v" => cell.value = Some(inside),
                        _ => cell.inline = Some(inside),
                    }
                }
                _ => {}
            }
        }
    }
}

fn plain(bytes: &[u8]) -> Option<String> {
    let tree = Tree::parse(bytes.to_vec())?;
    tree.text(0)
}

/// What is needed of a sheet before its rows can be put together: whether any row of any sheet moves.
pub(crate) struct Draft {
    raw: Raw,
    data: (usize, usize),
    end: usize,
    fills: Vec<Fill>,
    block: Block,
    formulas: bool,
    first: usize,
}

/// Finds the marks of a sheet.
pub(crate) fn draft(
    raw: Raw,
    texts: &HashMap<u32, Tree>,
    marks: &mut Marks,
) -> Result<Draft, Broken> {
    let part = raw.part.clone();
    draft_of(raw, texts, marks).ok_or(part)
}

fn draft_of(raw: Raw, texts: &HashMap<u32, Tree>, marks: &mut Marks) -> Option<Draft> {
    let bytes = &raw.bytes;
    std::str::from_utf8(bytes).ok()?;
    let mut walk = Walk::default();
    let from = loop {
        match walk.next(bytes)? {
            Token::Tag(span) if tag(bytes, span).local() == b"sheetData" => break span,
            Token::End => return None,
            Token::Tag(_) | Token::Text(_) | Token::Raw(_) | Token::Other(_) => {}
        }
    };
    let first = marks.all.len();
    let mut draft = Draft {
        data: (from.range().start, walk.at),
        end: walk.at,
        fills: Vec::new(),
        block: Block::sheet(),
        formulas: false,
        first,
        raw,
    };
    let bytes = &draft.raw.bytes;
    if tag(bytes, from).empty() {
        return Some(draft);
    }
    let mut lines = Lines { walk, last: 0 };
    let mut line = Line::default();
    // Rows with marks, and how many of their cells hold something else.
    let mut others: HashMap<u32, usize> = HashMap::new();
    while lines.next(bytes, &mut line)? {
        let before = draft.fills.len();
        let mut filled = 0;
        for cell in &line.cells {
            let place = || Place::Cell {
                sheet: draft.raw.name.clone(),
                row: line.number,
                column: cell.column,
            };
            if let Some((_, text)) = cell.formula {
                draft.formulas = true;
                filled += 1;
                if memchr::memmem::find(text.of(bytes), b"{{").is_some() {
                    marks.problem(Fault::Misplaced, &plain(text.of(bytes))?, place());
                }
                continue;
            }
            let t = tag(bytes, cell.tag);
            let own;
            let tree = match (t.get(b"t"), cell.value, cell.inline) {
                (Some(b"s"), Some(value), _) => {
                    filled += 1;
                    digits(value.of(bytes).trim_ascii()).and_then(|n| texts.get(&n))
                }
                (Some(b"inlineStr"), _, Some(inline)) => {
                    filled += 1;
                    own = Tree::parse(inline.of(bytes).to_vec())?;
                    Some(&own)
                }
                (Some(b"str"), Some(value), _) => {
                    filled += 1;
                    let text = [b"<t>", value.of(bytes), b"</t>"].concat();
                    own = Tree::parse(text)?;
                    Some(&own)
                }
                (_, value, _) => {
                    filled += usize::from(value.is_some());
                    None
                }
            };
            let Some(tree) = tree else { continue };
            let runs = runs(tree)?;
            let mut fill = Fill {
                row: line.number,
                column: cell.column,
                rest: Span::default(),
                style: t.number(b"s").unwrap_or(0),
                runs: Vec::new(),
                items: Vec::new(),
                room: Size::default(),
                dated: None,
            };
            if items(&runs, &mut fill, marks, &place) {
                fill.runs = runs.into_iter().map(|r| r.props).collect();
                draft.fills.push(fill);
                filled -= 1;
            }
        }
        if draft.fills.len() > before {
            others.insert(line.number, filled);
        }
    }
    draft.end = lines.walk.at;
    draft.sections(marks, &others);
    Some(draft)
}

/// Takes the text of a cell apart at its marks. False where it has none.
fn items(runs: &[Run], fill: &mut Fill, marks: &mut Marks, place: &dyn Fn() -> Place) -> bool {
    let all: String = runs.iter().map(|r| r.text.as_str()).collect();
    let spots = mark::find(&all, &marks.words);
    if spots.is_empty() {
        return false;
    }
    let mut found = Vec::new();
    for spot in spots {
        let shown = all.get(spot.at.clone()).unwrap_or_default();
        if let Some(id) = marks.add(spot.said, shown, place()) {
            found.push((spot.at, id));
        }
    }
    let mut from = 0;
    for (n, run) in runs.iter().enumerate() {
        let n = n as u32;
        let to = from + run.text.len();
        let mut at = from;
        for (spot, id) in &found {
            if spot.end <= from || spot.start >= to {
                continue;
            }
            if spot.start > at
                && let Some(text) = all.get(at..spot.start)
            {
                fill.items.push(Item::Text(n, text.to_owned()));
            }
            if spot.start >= from {
                fill.items.push(Item::Mark(n, *id));
            }
            at = spot.end.min(to);
        }
        if let Some(text) = all.get(at..to).filter(|t| !t.is_empty()) {
            fill.items.push(Item::Text(n, text.to_owned()));
        }
        from = to;
    }
    true
}

impl Draft {
    pub fn name(&self) -> &str {
        &self.raw.name
    }

    pub fn moves(&self) -> bool {
        self.block.moves()
    }

    pub fn changes(&self) -> bool {
        self.formulas || !self.fills.is_empty()
    }

    /// Finds out which rows belong together, and which marks stay within their cell.
    fn sections(&mut self, marks: &mut Marks, others: &HashMap<u32, usize>) {
        let mut home: HashMap<u32, usize> = HashMap::new();
        for (n, fill) in self.fills.iter().enumerate() {
            for item in &fill.items {
                if let Item::Mark(_, mark) = item {
                    home.insert(*mark, n);
                }
            }
        }
        let mut within = HashMap::new();
        for (open, close) in marks.pair(self.first) {
            let (Some(a), Some(b)) = (home.get(&open), home.get(&close)) else {
                continue;
            };
            if a == b {
                within.insert(open, close);
                continue;
            }
            let row = |n: &usize| self.fills.get(*n).map_or(0, |f| f.row);
            let block = Block {
                mark: Some(open),
                first: row(a),
                last: row(b),
                ..Block::default()
            };
            if !self.block.add(block) {
                marks.wrong(Fault::Crossed, open);
            }
        }
        for fill in &mut self.fills {
            fill.nest(marks, &within);
        }
        let mut only: Vec<u32> = Vec::new();
        self.block.each(&mut |block| {
            if block.first < block.last {
                only.extend([block.first, block.last]);
            }
        });
        only.sort_unstable();
        only.dedup();
        for row in only {
            let empty = self.fills.iter().filter(|f| f.row == row).all(|f| {
                f.items
                    .iter()
                    .all(|i| matches!(i, Item::Text(_, t) if t.trim().is_empty()))
            });
            if empty && others.get(&row) == Some(&0) {
                self.block.drop_row(row);
            }
        }
        for table in &self.raw.tables {
            let root = table.root();
            let t = table.tag(root);
            let area = t.text(b"ref").and_then(|r| Area::parse(&r));
            let Some((area, columns)) = area.and_then(|a| Some((a.clone(), a.columns?))) else {
                continue;
            };
            let head = t.number(b"headerRowCount").unwrap_or(1);
            let foot = t.number(b"totalsRowCount").unwrap_or(0);
            let (first, last) = (area.rows.0 + head, area.rows.1.saturating_sub(foot));
            for fill in &self.fills {
                let column = fill.column as u32 + 1;
                if fill.row >= area.rows.0
                    && fill.row < first
                    && (columns.0..=columns.1).contains(&column)
                {
                    // Excel wants these names to be the same in the table and in the cells.
                    for item in &fill.items {
                        if let Item::Mark(_, mark) | Item::Section(mark, _) = item {
                            marks.wrong(Fault::Misplaced, *mark);
                        }
                    }
                }
            }
            self.block.each(&mut |block| {
                if block.first < first && block.last >= area.rows.0 {
                    if let Some(mark) = block.mark {
                        marks.wrong(Fault::Misplaced, mark);
                    }
                } else if block.first <= first && block.last >= last {
                    block.keep = true;
                }
            });
        }
        self.block.number(&mut 0);
    }

    /// Puts the sheet together, once it is known which sheets have rows that move.
    pub fn finish(
        self,
        names: &dyn Fn(&str) -> Option<usize>,
        moving: &[bool],
        styles: &mut Styles,
        marks: &mut Marks,
    ) -> Result<Sheet, Broken> {
        let part = self.raw.part.clone();
        self.finish_of(names, moving, styles, marks).ok_or(part)
    }

    fn finish_of(
        self,
        names: &dyn Fn(&str) -> Option<usize>,
        moving: &[bool],
        styles: &mut Styles,
        marks: &mut Marks,
    ) -> Option<Sheet> {
        let any = moving.contains(&true);
        let moves = self.block.moves();
        // Rows above the first that is repeated stay where they are.
        let still = self.block.kids.first().map_or(ROWS, |k| k.first - 1);
        let mut bytes = self.raw.bytes;
        let data = tag(&bytes, Span::new(self.data.0, self.data.1));
        let prefix = String::from_utf8(data.name().strip_suffix(b"sheetData")?.to_vec()).ok()?;
        let empty = data.empty();
        let (start, inside) = self.data;
        let end = if empty { inside } else { self.end };
        let tail = bytes.get(end..)?;
        let close = memchr::memrchr(b'<', tail)?;
        let mut sheet = Sheet {
            part: self.raw.part,
            name: self.raw.name,
            head: Span::new(0, start),
            rows: Vec::new(),
            pieces: Vec::new(),
            formulas: Vec::new(),
            fills: self.fills,
            block: self.block,
            tail: Tree::parse(tail.get(..close)?.to_vec())?,
            margins: Vec::new(),
            prefix,
            pictured: false,
            drawing: self.raw.drawing.map(|d| (d, true)),
            bytes: Vec::new(),
        };
        let mut build = Builder {
            bytes: &mut bytes,
            sheet: &mut sheet,
            names,
            moving,
            any,
            shared: HashMap::new(),
            fill: 0,
            heights: HashMap::new(),
        };
        if !empty {
            let mut lines = Lines {
                walk: Walk { at: inside },
                last: 0,
            };
            let mut line = Line::default();
            while lines.next(build.bytes, &mut line)? {
                build.line(&line, moves && line.number > still)?;
            }
        }
        let heights = std::mem::take(&mut build.heights);
        sheet.bytes = bytes;
        sheet.head(start)?;
        sheet.margins(marks)?;
        sheet.pictures(marks, &heights);
        for fill in &mut sheet.fills {
            if let [Item::Mark(_, mark)] = fill.items.as_slice() {
                marks.set_alone(*mark);
                fill.dated = styles.dated(fill.style);
            }
        }
        Some(sheet)
    }
}

impl Fill {
    /// Leaves out the marks that mean rows, and joins those that mean a stretch of this text.
    fn nest(&mut self, marks: &Marks, within: &HashMap<u32, u32>) {
        let mut open: Vec<usize> = Vec::new();
        let mut items: Vec<Item> = Vec::new();
        for item in std::mem::take(&mut self.items) {
            let Item::Mark(_, mark) = item else {
                items.push(item);
                continue;
            };
            match marks.act(mark) {
                Some(Act::Each | Act::If | Act::Unless) => {
                    if within.contains_key(&mark) {
                        open.push(items.len());
                        items.push(Item::Section(mark, 0));
                    }
                }
                Some(Act::End) => {
                    if within.values().any(|end| *end == mark)
                        && let Some(at) = open.pop()
                    {
                        let here = items.len() as u32;
                        if let Some(Item::Section(_, end)) = items.get_mut(at) {
                            *end = here;
                        }
                    }
                }
                Some(Act::Text | Act::Picture(_)) | None => items.push(item),
            }
        }
        self.items = items;
    }
}

struct Builder<'b> {
    bytes: &'b mut Vec<u8>,
    sheet: &'b mut Sheet,
    names: &'b dyn Fn(&str) -> Option<usize>,
    moving: &'b [bool],
    /// Whether rows move in any sheet, so that formulas have to follow.
    any: bool,
    shared: HashMap<u32, (Vec<Bit>, u32, usize)>,
    fill: usize,
    heights: HashMap<u32, f64>,
}

impl Builder<'_> {
    fn add(&mut self, bytes: &[u8]) {
        let from = self.bytes.len();
        self.bytes.extend_from_slice(bytes);
        self.put(Span::new(from, self.bytes.len()));
    }

    fn put(&mut self, span: Span) {
        if span.is_empty() {
            return;
        }
        let begins = self.sheet.pieces.len() as u32;
        let fresh = self.sheet.rows.last().is_some_and(|r| r.from == begins);
        if !fresh
            && let Some(Piece::Bytes(last)) = self.sheet.pieces.last_mut()
            && last.to == span.from
        {
            last.to = span.to;
            return;
        }
        self.sheet.pieces.push(Piece::Bytes(span));
    }

    /// The attributes of a tag without some of them.
    fn rest(&self, span: Span, without: &[&[u8]]) -> Vec<u8> {
        let mut out = Vec::new();
        for (name, value) in tag(self.bytes, span).attributes() {
            if !without.contains(&name) {
                out.push(b' ');
                out.extend_from_slice(name);
                out.extend_from_slice(b"=\"");
                quoted(value, &mut out);
                out.push(b'"');
            }
        }
        out
    }

    fn line(&mut self, line: &Line, moves: bool) -> Option<()> {
        let from = self.sheet.pieces.len() as u32;
        let fills = self
            .sheet
            .fills
            .get(self.fill)
            .is_some_and(|f| f.row == line.number);
        let formulas = line.cells.iter().any(|c| c.formula.is_some());
        let t = tag(self.bytes, line.tag);
        if let Some(height) = t.text(b"ht").and_then(|h| h.parse().ok()) {
            self.heights.insert(line.number, height);
        }
        if !moves && !fills && !formulas {
            // Rows that stay as they are go out in one piece.
            if let Some(Piece::Bytes(last)) = self.sheet.pieces.last_mut()
                && self
                    .bytes
                    .get(last.range().end..line.span.range().start)
                    .is_some_and(|gap| gap.iter().all(u8::is_ascii_whitespace))
                && last.range().end <= line.span.range().start
            {
                last.to = line.span.to;
                return Some(());
            }
            self.sheet.pieces.push(Piece::Bytes(line.span));
            self.sheet.rows.push(Row {
                number: line.number,
                from,
                to: from + 1,
            });
            return Some(());
        }
        self.sheet.rows.push(Row {
            number: line.number,
            from,
            to: from,
        });
        let prefix = self.sheet.prefix.clone();
        // A row whose height nobody chose gets the one its new text needs.
        let loose = fills && !t.yes(b"customHeight", false);
        let without: &[&[u8]] = if loose { &[b"r", b"ht"] } else { &[b"r"] };
        let rest = self.rest(line.tag, without);
        self.add(format!("<{prefix}row r=\"").as_bytes());
        self.sheet.pieces.push(Piece::Row);
        self.add(&[b"\"", rest.as_slice(), b">"].concat());
        for cell in &line.cells {
            self.cell(line.number, cell)?;
        }
        self.add(format!("</{prefix}row>").as_bytes());
        let to = self.sheet.pieces.len() as u32;
        self.sheet.rows.last_mut()?.to = to;
        Some(())
    }

    fn cell(&mut self, row: u32, cell: &Cell) -> Option<()> {
        let prefix = self.sheet.prefix.clone();
        let head = format!("<{prefix}c r=\"{}", letters(cell.column));
        let here = self
            .sheet
            .fills
            .get(self.fill)
            .is_some_and(|f| (f.row, f.column) == (row, cell.column));
        if here {
            let rest = self.rest(cell.tag, &[b"r", b"t"]);
            let from = self.bytes.len();
            self.bytes.extend_from_slice(&rest);
            let rest = Span::new(from, self.bytes.len());
            self.sheet.fills.get_mut(self.fill)?.rest = rest;
            self.sheet.pieces.push(Piece::Fill(self.fill as u32));
            self.fill += 1;
            return Some(());
        }
        self.add(head.as_bytes());
        self.sheet.pieces.push(Piece::Row);
        let Some((first, text)) = cell.formula else {
            let rest = self.rest(cell.tag, &[b"r"]);
            if cell.inside.is_empty() {
                self.add(&[b"\"", rest.as_slice(), b"/>"].concat());
            } else {
                self.add(&[b"\"", rest.as_slice(), b">"].concat());
                self.put(cell.inside);
                self.add(format!("</{prefix}c>").as_bytes());
            }
            return Some(());
        };
        let rest = self.rest(cell.tag, &[b"r", b"t"]);
        self.add(&[b"\"", rest.as_slice(), b">"].concat());
        self.formula(row, cell.column, first, text)?;
        self.add(format!("</{prefix}c>").as_bytes());
        Some(())
    }

    /// Writes a formula without the value it had: that was the one of the template.
    fn formula(&mut self, row: u32, column: usize, first: Span, inside: Span) -> Option<()> {
        let prefix = self.sheet.prefix.clone();
        let close = format!("</{prefix}f>");
        if !self.any {
            self.put(first);
            if !inside.is_empty() {
                self.put(inside);
            }
            if !tag(self.bytes, first).empty() {
                self.add(close.as_bytes());
            }
            return Some(());
        }
        let text = plain(inside.of(self.bytes))?;
        let t = tag(self.bytes, first);
        let kind = t.get(b"t").unwrap_or_default().to_vec();
        let mut array = None;
        let mut bits = formula::parse(&text, self.names);
        let without: &[&[u8]] = match kind.as_slice() {
            b"shared" => {
                let id = t.number(b"si")?;
                if text.trim().is_empty() {
                    let (master, r, c) = self.shared.get(&id)?;
                    let down = i64::from(row) - i64::from(*r);
                    bits = formula::shared(master, down, column as i64 - *c as i64);
                } else {
                    self.shared.insert(id, (bits.clone(), row, column));
                }
                &[b"t", b"si", b"ref"]
            }
            b"array" | b"dataTable" => {
                array = t.text(b"ref").and_then(|r| Area::parse(&r));
                &[b"ref"]
            }
            _ => &[],
        };
        let own = self.sheet.block.moves();
        let moving = self.moving;
        let bits = formula::settle(bits, &|area| {
            area.of.map_or(own, |n| moving.get(n) == Some(&true))
        });
        let rest = self.rest(first, without);
        self.add(&[b"<", prefix.as_bytes(), b"f", rest.as_slice()].concat());
        let n = self.sheet.formulas.len() as u32;
        if array.is_some() {
            self.add(b" ref=\"");
            self.sheet.pieces.push(Piece::Array(n));
            self.add(b"\"");
        }
        self.add(b">");
        self.sheet.pieces.push(Piece::Formula(n));
        self.add(close.as_bytes());
        self.sheet.formulas.push((bits, array));
        Some(())
    }
}

impl Sheet {
    pub fn size(&self) -> usize {
        self.bytes.len()
            + self.tail.bytes.len()
            + self.pieces.len() * size_of::<Piece>()
            + self.rows.len() * size_of::<Row>()
            + self.fills.len() * size_of::<Fill>()
    }

    /// Leaves out what is said about how far the sheet goes: it may go further.
    fn head(&mut self, end: usize) -> Option<()> {
        let mut walk = Walk::default();
        while walk.at < end {
            let Token::Tag(span) = walk.next(&self.bytes)? else {
                continue;
            };
            if tag(&self.bytes, span).local() == b"dimension" {
                let head = [
                    self.bytes.get(..span.range().start)?,
                    self.bytes.get(span.range().end..end)?,
                ]
                .concat();
                let from = self.bytes.len();
                self.bytes.extend_from_slice(&head);
                self.head = Span::new(from, self.bytes.len());
                break;
            }
        }
        Some(())
    }

    /// The marks in what is printed above and below the pages.
    fn margins(&mut self, marks: &mut Marks) -> Option<()> {
        let Some(margin) = self.tail.child(0, b"headerFooter") else {
            return Some(());
        };
        for id in self.tail.elements(margin).collect::<Vec<_>>() {
            let text = self.tail.text(id)?;
            let mut bits = Vec::new();
            let mut at = 0;
            for spot in mark::find(&text, &marks.words) {
                let place = Place::Margin {
                    sheet: self.name.clone(),
                };
                let shown = text.get(spot.at.clone())?;
                if let Some(mark) = marks.add(spot.said, shown, place) {
                    if marks.act(mark) != Some(Act::Text) {
                        marks.wrong(Fault::Misplaced, mark);
                    }
                    bits.push(Stretch::Text(text.get(at..spot.at.start)?.to_owned()));
                    bits.push(Stretch::Mark(mark));
                }
                at = spot.at.end;
            }
            if !bits.is_empty() {
                bits.push(Stretch::Text(text.get(at..)?.to_owned()));
                self.margins.push((id, bits));
            }
        }
        Some(())
    }

    /// How much room each picture has: its cell, or all cells made one with it.
    fn pictures(&mut self, marks: &mut Marks, heights: &HashMap<u32, f64>) {
        let mut any = false;
        let pictures = |fill: &Fill, marks: &Marks| {
            fill.items.iter().any(
                |i| matches!(i, Item::Mark(_, m) if matches!(marks.act(*m), Some(Act::Picture(_)))),
            )
        };
        let mut usual = (64.0, 15.0);
        let mut widths: Vec<(u32, u32, f64)> = Vec::new();
        let mut walk = Walk::default();
        while let Some(piece) = walk.next(&self.bytes) {
            let Token::Tag(span) = piece else {
                if piece == Token::End {
                    break;
                }
                continue;
            };
            let t = tag(&self.bytes, span);
            let number = |name: &[u8]| t.text(name).and_then(|v| v.parse::<f64>().ok());
            match t.local() {
                b"sheetFormatPr" => {
                    usual.0 = number(b"defaultColWidth").map_or(usual.0, |w| w * 7.0);
                    usual.1 = number(b"defaultRowHeight").unwrap_or(usual.1);
                }
                b"col" => {
                    if let (Some(from), Some(to), Some(width)) =
                        (t.number(b"min"), t.number(b"max"), number(b"width"))
                    {
                        widths.push((from, to, width * 7.0));
                    }
                }
                b"sheetData" => break,
                _ => {}
            }
        }
        let merged: Vec<Area> = self
            .tail
            .child(0, b"mergeCells")
            .map(|m| {
                self.tail
                    .elements(m)
                    .filter_map(|c| Area::parse(&self.tail.tag(c).text(b"ref")?))
                    .collect()
            })
            .unwrap_or_default();
        for fill in &mut self.fills {
            if !pictures(fill, marks) {
                continue;
            }
            any = true;
            if fill.items.len() > 1 {
                for item in &fill.items {
                    if let Item::Mark(_, m) = item
                        && matches!(marks.act(*m), Some(Act::Picture(_)))
                    {
                        marks.wrong(Fault::Misplaced, *m);
                    }
                }
            }
            let column = fill.column as u32 + 1;
            let (columns, rows) = merged
                .iter()
                .find(|a| a.columns.is_some_and(|c| c.0 == column) && a.rows.0 == fill.row)
                .map_or(((column, column), (fill.row, fill.row)), |a| {
                    (a.columns.unwrap_or((column, column)), a.rows)
                });
            let width: f64 = (columns.0..=columns.1)
                .map(|c| {
                    let own = widths
                        .iter()
                        .find(|(from, to, _)| (*from..=*to).contains(&c));
                    own.map_or(usual.0, |w| w.2)
                })
                .sum();
            let height: f64 = (rows.0..=rows.1.min(rows.0 + 10_000))
                .map(|r| heights.get(&r).copied().unwrap_or(usual.1))
                .sum();
            // A pixel is left free on each side, for the lines around the cell.
            let units = |n: f64| Some((n - 2.0 * 9525.0).clamp(9525.0, 2e9) as u32);
            fill.room = Size {
                width: units(width * 9525.0),
                height: units(height * 12_700.0),
            };
        }
        self.pictured = any;
        if any && self.drawing.is_none() {
            self.drawing = Some((String::new(), false));
        }
    }
}

/// The looks of cells, and those that are added for days in cells that do not say how they show them.
pub(crate) struct Styles {
    pub tree: Tree,
    cells: u32,
    looks: Vec<u32>,
    own: HashMap<u32, Shows>,
    added: HashMap<u32, u32>,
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
        })
    }

    fn format(&self, style: u32) -> u32 {
        let look = self.looks.get(style as usize);
        look.and_then(|l| self.tree.tag(*l).number(b"numFmtId"))
            .unwrap_or(0)
    }

    /// The first of four looks like this one, that show a day, a day with a time, a time, and hours; none where it shows days itself.
    fn dated(&mut self, style: u32) -> Option<u32> {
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
        let first = self.tree.elements(self.cells).count() as u32;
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
        }
        self.tree.set(self.cells, "count", &(first + 4).to_string());
        self.added.insert(style, first);
        Some(first)
    }

    pub fn changed(&self) -> bool {
        !self.added.is_empty()
    }
}

impl Book {
    pub fn new(from_1904: bool) -> Self {
        Self {
            from_1904,
            ..Self::default()
        }
    }

    pub fn moves(&self) -> bool {
        self.sheets.iter().any(|s| s.block.moves())
    }

    /// Takes in a part that follows the rows of a sheet, or of all of them.
    pub fn follow(
        &mut self,
        part: &str,
        kind: Follows,
        sheet: Option<usize>,
        bytes: Vec<u8>,
    ) -> Option<()> {
        self.followers.push(Follower {
            part: part.to_owned(),
            kind,
            sheet,
            tree: Tree::parse(bytes)?,
        });
        Some(())
    }

    pub fn shapes(&mut self, sheet: usize, bytes: Vec<u8>) -> Option<()> {
        self.shapes.push(Shapes {
            sheet,
            text: String::from_utf8(bytes).ok()?,
        });
        Some(())
    }

    fn sheet(&self, name: &str) -> Option<usize> {
        let name = name.to_lowercase();
        self.sheets
            .iter()
            .position(|s| s.name.to_lowercase() == name)
    }
}

/// Where all rows of a workbook are now.
pub(crate) struct Moved<'b> {
    book: &'b Book,
    laid: Vec<Laid>,
}

impl<'b> Moved<'b> {
    /// Where a place named in a sheet is now; for a range none of whose rows is left, an empty place if `adds` says it may be.
    fn place(
        &self,
        area: &Area,
        sheet: Option<usize>,
        path: &rows::Path,
        adds: bool,
    ) -> Option<Area> {
        let of = area.of.or(sheet)?;
        let (block, laid) = (&self.book.sheets.get(of)?.block, self.laid.get(of)?);
        let path = if Some(of) == sheet { path } else { &[] };
        let found = rows::area(laid, block, area, path);
        if found.is_none() && (area.sums != Sums::No || adds) {
            // The last row of a sheet is as good as always empty.
            return Some(Area {
                rows: (ROWS, ROWS),
                ..area.clone()
            });
        }
        found
    }

    /// Names the copies of a place one by one where others stand between them, such as the sums of groups: they are not to be added again.
    /// False where they are one below the other, or too many.
    fn apart(
        &self,
        area: &Area,
        sheet: Option<usize>,
        path: &rows::Path,
        out: &mut String,
    ) -> bool {
        let Some(of) = area.of.or(sheet).filter(|_| area.sums == Sums::Many) else {
            return false;
        };
        let (Some(at), Some(laid)) = (self.book.sheets.get(of), self.laid.get(of)) else {
            return false;
        };
        let path = if Some(of) == sheet { path } else { &[] };
        let all = rows::copies(laid, &at.block, area, path, true);
        if !(2..=200).contains(&all.len()) {
            return false;
        }
        for (n, copy) in all.iter().enumerate() {
            if n > 0 {
                out.push(',');
            }
            copy.write(out);
        }
        true
    }

    fn formula(
        &self,
        bits: &[Bit],
        sheet: Option<usize>,
        path: &rows::Path,
        adds: bool,
        out: &mut String,
    ) {
        for bit in bits {
            match bit {
                Bit::Text(text) => out.push_str(text),
                Bit::Area(area) if self.apart(area, sheet, path, out) => {}
                Bit::Area(area) => match self.place(area, sheet, path, adds) {
                    Some(area) => area.write(out),
                    None => {
                        out.push_str(&area.sheet);
                        out.push_str("#REF!");
                    }
                },
            }
        }
    }

    fn text(&self, text: &str, sheet: Option<usize>, adds: bool) -> String {
        let mut out = String::new();
        let bits = formula::parse(text, &|name| self.book.sheet(name));
        self.formula(&bits, sheet, &[], adds, &mut out);
        out
    }

    fn formula_of(&self, tree: &mut Tree, id: u32, sheet: Option<usize>, adds: bool) {
        if let Some(text) = tree.text(id) {
            let text = self.text(&text, sheet, adds);
            tree.set_text(id, &text);
        }
    }

    fn whole(&self, place: &str, sheet: usize) -> Option<String> {
        let area = Area::parse(place)?;
        let wide = Area {
            range: true,
            ..area.clone()
        };
        let mut found = self.place(&wide, Some(sheet), &[], false)?;
        found.range = area.range || found.rows.0 != found.rows.1;
        Some(found.written())
    }

    fn copies(&self, place: &str, sheet: usize, joined: bool) -> Vec<Area> {
        let (Some(area), Some(of), Some(laid)) = (
            Area::parse(place),
            self.book.sheets.get(sheet),
            self.laid.get(sheet),
        ) else {
            return Vec::new();
        };
        rows::copies(laid, &of.block, &area, &[], joined)
    }

    /// Several places, one behind the other; none where nothing is left of them.
    fn several(&self, places: &str, sheet: usize) -> Option<String> {
        let mut out = String::new();
        for place in places.split_whitespace() {
            let mut all = self.copies(place, sheet, true);
            // More than a rule may be for: then all between the first and the last.
            if all.len() > 4000 {
                all = self
                    .whole(place, sheet)
                    .and_then(|w| Area::parse(&w))
                    .into_iter()
                    .collect();
            }
            for area in all {
                if !out.is_empty() {
                    out.push(' ');
                }
                area.write(&mut out);
            }
        }
        (!out.is_empty()).then_some(out)
    }

    /// A row counted from 0, as drawings do.
    fn zero(&self, row: &str, sheet: usize, pick: rows::Pick) -> Option<u32> {
        let row: u32 = row.trim().parse().ok()?;
        let block = &self.book.sheets.get(sheet)?.block;
        rows::find(self.laid.get(sheet)?, block, row.checked_add(1)?, pick, &[])
            .map(|r| r.max(1) - 1)
    }

    /// What stands behind the rows of a sheet.
    fn tail(&self, n: usize, tree: &mut Tree) {
        for id in tree.elements(0).collect::<Vec<_>>() {
            match tree.local(id) {
                b"mergeCells" | b"hyperlinks" => {
                    let merges = tree.local(id) == b"mergeCells";
                    let mut kids = Vec::new();
                    for kid in tree.elements(id).collect::<Vec<_>>() {
                        let place = tree.tag(kid).text(b"ref").unwrap_or_default();
                        for area in self.copies(&place, n, false) {
                            if merges && !area.range {
                                continue;
                            }
                            let what = tree.what(kid);
                            let copy = tree.node(id, what, Vec::new());
                            tree.set(copy, "ref", &area.written());
                            kids.push(copy);
                        }
                    }
                    Self::count(tree, id, kids);
                }
                b"rowBreaks" => {
                    let mut kids = Vec::new();
                    for kid in tree.elements(id).collect::<Vec<_>>() {
                        let row = tree.tag(kid).number(b"id").unwrap_or(0);
                        let found =
                            self.laid
                                .get(n)
                                .zip(self.book.sheets.get(n))
                                .and_then(|(l, s)| {
                                    rows::find(l, &s.block, row.max(1), rows::Pick::Last, &[])
                                });
                        if let Some(row) = found.filter(|r| *r > 0) {
                            tree.set(kid, "id", &row.to_string());
                            kids.push(kid);
                        }
                    }
                    Self::count(tree, id, kids);
                    if tree.tag(id).get(b"manualBreakCount").is_some() {
                        let count = tree.kids(id).len().to_string();
                        tree.set(id, "manualBreakCount", &count);
                    }
                }
                _ => self.rules(n, tree, id),
            }
        }
    }

    fn count(tree: &mut Tree, id: u32, kids: Vec<u32>) {
        if kids.is_empty() {
            tree.remove(id);
            return;
        }
        if tree.tag(id).get(b"count").is_some() {
            tree.set(id, "count", &kids.len().to_string());
        }
        tree.set_kids(id, kids);
    }

    /// Rules for places, filters and what newer programs add to them.
    fn rules(&self, n: usize, tree: &mut Tree, top: u32) {
        let mut gone = Vec::new();
        for id in tree.all(top) {
            match tree.local(id) {
                b"formula" | b"formula1" | b"formula2" | b"f" => {
                    // A rule of a newer sort keeps its formula one level deeper.
                    if tree.elements(id).next().is_none() {
                        self.formula_of(tree, id, Some(n), false);
                    }
                }
                b"sqref" => {
                    let text = tree.text(id).unwrap_or_default();
                    match self.several(&text, n) {
                        Some(to) => tree.set_text(id, &to),
                        None => gone.push(tree.up(id)),
                    }
                }
                _ => {}
            }
            if let Some(places) = tree.tag(id).text(b"sqref") {
                match self.several(&places, n) {
                    Some(to) => tree.set(id, "sqref", &to),
                    None => gone.push(id),
                }
            }
            if let Some(place) = tree.tag(id).text(b"ref") {
                match self.whole(&place, n) {
                    Some(to) => tree.set(id, "ref", &to),
                    None => gone.push(id),
                }
            }
        }
        for id in gone {
            let up = tree.up(id);
            tree.remove(id);
            let left = tree.elements(up).count();
            if up != 0
                && id != top
                && matches!(
                    tree.local(up),
                    b"dataValidations"
                        | b"conditionalFormattings"
                        | b"ignoredErrors"
                        | b"protectedRanges"
                        | b"sparklines"
                )
            {
                if left == 0 {
                    tree.remove(up);
                } else if tree.tag(up).get(b"count").is_some() {
                    tree.set(up, "count", &left.to_string());
                }
            }
        }
    }

    /// A part other than a sheet, as it is now that rows have moved.
    pub fn follower(&self, follower: &Follower) -> Vec<u8> {
        let mut tree = follower.tree.clone();
        let root = tree.root();
        let all = tree.all(root);
        match (follower.kind, follower.sheet) {
            (Follows::Workbook, _) => {
                for id in all {
                    if tree.local(id) == b"definedName" {
                        // Names of Excel itself, such as what is printed, need no place when it is gone.
                        let own = tree.tag(id).get(b"name");
                        let own = own.is_some_and(|n| n.starts_with(b"_xlnm."));
                        self.formula_of(&mut tree, id, None, !own);
                    }
                }
            }
            (Follows::Chart, _) => {
                let mut caches = Vec::new();
                for id in all {
                    match tree.local(id) {
                        b"f" => self.formula_of(&mut tree, id, None, true),
                        b"numCache" | b"strCache" | b"multiLvlStrCache" => caches.push(id),
                        _ => {}
                    }
                }
                for id in caches {
                    tree.remove(id);
                }
            }
            (Follows::Pivot, _) => {
                for id in all {
                    if tree.local(id) == b"worksheetSource"
                        && let Some(sheet) = tree.tag(id).text(b"sheet")
                        && let Some(n) = self.book.sheet(&sheet)
                        && let Some(place) = tree.tag(id).text(b"ref")
                        && let Some(to) = self.whole(&place, n)
                    {
                        tree.set(id, "ref", &to);
                    }
                }
                tree.set(root, "refreshOnLoad", "1");
            }
            (Follows::Table, Some(n)) => {
                for id in all {
                    match tree.local(id) {
                        b"table" | b"autoFilter" | b"sortState" | b"sortCondition" => {
                            if let Some(place) = tree.tag(id).text(b"ref")
                                && let Some(to) = self.whole(&place, n)
                            {
                                tree.set(id, "ref", &to);
                            }
                        }
                        b"calculatedColumnFormula" | b"totalsRowFormula" => {
                            self.formula_of(&mut tree, id, Some(n), true);
                        }
                        _ => {}
                    }
                }
            }
            (Follows::Comments, Some(n)) => {
                for id in all {
                    if !matches!(tree.local(id), b"comment" | b"threadedComment") {
                        continue;
                    }
                    let place = tree.tag(id).text(b"ref").unwrap_or_default();
                    let to = Area::parse(&place).and_then(|a| self.place(&a, Some(n), &[], false));
                    match to {
                        Some(to) => tree.set(id, "ref", &to.written()),
                        None => tree.remove(id),
                    }
                }
            }
            (Follows::Drawing, Some(n)) => {
                for id in all {
                    if tree.local(id) != b"row" {
                        continue;
                    }
                    let end = tree.local(tree.up(id)) == b"to";
                    let pick = if end {
                        rows::Pick::Last
                    } else {
                        rows::Pick::First
                    };
                    let text = tree.text(id).unwrap_or_default();
                    if let Some(row) = self.zero(&text, n, pick) {
                        tree.set_text(id, &row.to_string());
                    }
                }
            }
            (Follows::Table | Follows::Comments | Follows::Drawing, None) => {}
        }
        tree.written()
    }

    /// The boxes of comments, where their cells are now.
    pub fn shapes(&self, shapes: &Shapes) -> String {
        let mut out = String::with_capacity(shapes.text.len());
        let mut rest = shapes.text.as_str();
        while let Some(at) = rest.find("<v:shape ") {
            let (before, shape) = rest.split_at(at);
            out.push_str(before);
            let end = shape.find("</v:shape>").map_or(shape.len(), |e| e + 10);
            let (shape, after) = shape.split_at(end);
            rest = after;
            let row = shape
                .split_once("<x:Row>")
                .and_then(|(a, r)| r.split_once("</x:Row>").map(|(row, b)| (a, row, b)));
            match row {
                Some((a, row, b)) => {
                    if let Some(row) = self.zero(row, shapes.sheet, rows::Pick::One) {
                        out.push_str(&format!("{a}<x:Row>{row}</x:Row>{b}"));
                    }
                }
                None => out.push_str(shape),
            }
        }
        out.push_str(rest);
        out
    }
}

/// Where a sheet is being written, and what it is for.
struct At<'a, 'b> {
    moved: &'a Moved<'b>,
    n: usize,
    sheet: &'b Sheet,
    anchors: Vec<Anchor>,
    out: Vec<u8>,
}

impl<'d> Render<'d> {
    /// Finds out where the rows of all sheets go.
    pub(super) fn moved<'b>(
        &mut self,
        book: &'b Book,
        scope: &Scope<'_, 'd>,
    ) -> Result<Moved<'b>, Error> {
        let mut laid = Vec::with_capacity(book.sheets.len());
        for sheet in &book.sheets {
            laid.push(self.lay(&sheet.block, 1, scope)?.0);
        }
        Ok(Moved { book, laid })
    }

    /// Writes a sheet into the archive and gives the pictures that belong over it.
    pub(super) fn sheet<W: Write>(
        &mut self,
        zip: &mut zip::Writer<W>,
        moved: &Moved<'_>,
        n: usize,
        scope: &Scope<'_, 'd>,
    ) -> Result<Vec<Anchor>, Error> {
        let (Some(sheet), Some(laid)) = (moved.book.sheets.get(n), moved.laid.get(n)) else {
            return Ok(Vec::new());
        };
        zip.begin(&sheet.part)?;
        let prefix = &sheet.prefix;
        let mut at = At {
            moved,
            n,
            sheet,
            anchors: Vec::new(),
            out: std::mem::take(&mut self.out),
        };
        at.out.clear();
        at.out.extend_from_slice(sheet.head.of(&sheet.bytes));
        at.out
            .extend_from_slice(format!("<{prefix}sheetData>").as_bytes());
        self.block(
            zip,
            &mut at,
            &sheet.block,
            laid,
            scope,
            &mut Vec::new(),
            false,
        )?;
        let At {
            mut out, anchors, ..
        } = at;
        out.extend_from_slice(format!("</{prefix}sheetData>").as_bytes());
        let mut tail = sheet.tail.clone();
        if sheet.block.moves() || moved.book.moves() {
            moved.tail(n, &mut tail);
        }
        for (id, bits) in &sheet.margins {
            let mut text = String::new();
            for bit in bits {
                match bit {
                    Stretch::Text(t) => text.push_str(t),
                    // A single & begins an instruction there.
                    Stretch::Mark(mark) => {
                        text.push_str(&self.words(*mark, scope)?.replace('&', "&&"))
                    }
                }
            }
            tail.set_text(*id, &text);
        }
        if let Some((_, false)) = sheet.drawing
            && !anchors.is_empty()
        {
            let text = format!(
                "<{prefix}drawing xmlns:r=\"{RELATIONS}\" r:id=\"{}\"/>",
                self.tag
            );
            let span = tail.add(text.as_bytes());
            let new = tail.node(0, What::Bytes(span), Vec::new());
            let mut kids = tail.kids(0).to_vec();
            let before = kids
                .iter()
                .position(|k| AFTER_DRAWING.contains(&tail.local(*k)))
                .unwrap_or(kids.len());
            kids.insert(before, new);
            tail.set_kids(0, kids);
        }
        tail.write(0, &mut out);
        let root = tag_name(&sheet.bytes, prefix);
        out.extend_from_slice(format!("</{root}>").as_bytes());
        self.wrote(out.len())?;
        zip.write(&out)?;
        self.out = out;
        zip.end()?;
        Ok(anchors)
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "one repetition of rows needs all of them"
    )]
    fn block<W: Write>(
        &mut self,
        zip: &mut zip::Writer<W>,
        at: &mut At<'_, '_>,
        block: &Block,
        laid: &Laid,
        scope: &Scope<'_, 'd>,
        path: &mut Vec<(u32, u32)>,
        blank: bool,
    ) -> Result<(), Error> {
        let mut to = laid.start;
        let mut from = block.first;
        for (kid, repeat) in block.kids.iter().zip(&laid.kids) {
            self.rows(zip, at, (from, kid.first - 1), to, scope, path, blank)?;
            to = repeat.start + repeat.total;
            from = kid.last + 1;
            let Some(mark) = kid.mark else { continue };
            let (_, list) = self.times(mark, scope)?;
            for n in 0..repeat.count {
                let inner = list
                    .filter(|_| !repeat.blank)
                    .map(|l| scope.row(l, n as usize));
                let scope = inner.as_ref().unwrap_or(scope);
                path.push((kid.id, n));
                let copy = repeat.copy(kid, n);
                self.block(zip, at, kid, &copy, scope, path, blank || repeat.blank)?;
                path.pop();
            }
        }
        self.rows(zip, at, (from, block.last), to, scope, path, blank)
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "one repetition of rows needs all of them"
    )]
    fn rows<W: Write>(
        &mut self,
        zip: &mut zip::Writer<W>,
        at: &mut At<'_, '_>,
        (from, last): (u32, u32),
        to: u32,
        scope: &Scope<'_, 'd>,
        path: &rows::Path,
        blank: bool,
    ) -> Result<(), Error> {
        let sheet = at.sheet;
        let first = sheet.rows.partition_point(|r| r.number < from);
        for row in sheet.rows.get(first..).unwrap_or_default() {
            if row.number > last {
                break;
            }
            let number = to + (row.number - from);
            if number > ROWS {
                return Err(Error::TooLarge(Limit::Rows));
            }
            let mut text = String::new();
            let digits = number.to_string();
            let pieces = sheet.pieces.get(row.from as usize..row.to as usize);
            for piece in pieces.unwrap_or_default() {
                match piece {
                    Piece::Bytes(span) => at.out.extend_from_slice(span.of(&sheet.bytes)),
                    Piece::Row => at.out.extend_from_slice(digits.as_bytes()),
                    Piece::Formula(n) => {
                        if let Some((bits, _)) = sheet.formulas.get(*n as usize) {
                            text.clear();
                            at.moved.formula(bits, Some(at.n), path, false, &mut text);
                            at.out.extend_from_slice(text.as_bytes());
                        }
                    }
                    Piece::Array(n) => {
                        if let Some((_, Some(area))) = sheet.formulas.get(*n as usize) {
                            let area = at.moved.place(area, Some(at.n), path, false);
                            text.clear();
                            area.unwrap_or_else(|| Area::cell(number)).write(&mut text);
                            at.out.extend_from_slice(text.as_bytes());
                        }
                    }
                    Piece::Fill(n) => {
                        if let Some(fill) = sheet.fills.get(*n as usize) {
                            self.fill(at, fill, number, scope, blank)?;
                        }
                    }
                }
            }
            if at.out.len() > FULL {
                self.wrote(at.out.len())?;
                zip.write(&at.out)?;
                at.out.clear();
            }
        }
        Ok(())
    }

    fn fill(
        &mut self,
        at: &mut At<'_, '_>,
        fill: &Fill,
        row: u32,
        scope: &Scope<'_, 'd>,
        blank: bool,
    ) -> Result<(), Error> {
        let prefix = &at.sheet.prefix;
        let rest = fill.rest.of(&at.sheet.bytes);
        let begin = at.out.len();
        for bit in [b"<", prefix.as_bytes(), b"c r=\""] {
            at.out.extend_from_slice(bit);
        }
        at.out.extend_from_slice(letters(fill.column).as_bytes());
        at.out.extend_from_slice(row.to_string().as_bytes());
        at.out.push(b'"');
        let head = at.out.len();
        at.out.extend_from_slice(rest);
        if let [Item::Mark(_, mark)] = fill.items.as_slice()
            && !blank
        {
            if matches!(self.marks.act(*mark), Some(Act::Picture(_))) {
                if let Some((id, width, height)) = self.picture(*mark, scope, fill.room)? {
                    at.anchors.push(Anchor {
                        column: fill.column,
                        row,
                        id,
                        size: (width, height),
                    });
                }
                at.out.extend_from_slice(b"/>");
                return Ok(());
            }
            if let Found::Value(value) = self.find(*mark, scope) {
                let mut cell = Vec::new();
                match typed(value, at.moved.book.from_1904, &mut cell) {
                    Some(Typed::Nothing) => {
                        at.out.extend_from_slice(b"/>");
                        return Ok(());
                    }
                    Some(Typed::Bad(wrong)) => {
                        return Err(Error::BadValue {
                            row: row.into(),
                            column: fill.column,
                            wrong,
                        });
                    }
                    Some(sort) => {
                        if let (Typed::Dated(n), Some(first)) = (sort, fill.dated) {
                            // The same look, but one that shows a day.
                            at.out.truncate(head);
                            at.out
                                .extend_from_slice(format!(" s=\"{}\"", first + n).as_bytes());
                        }
                        let kind: &[u8] = if matches!(sort, Typed::Bool) {
                            b" t=\"b\""
                        } else {
                            b""
                        };
                        at.out.extend_from_slice(kind);
                        for bit in [
                            b"><",
                            prefix.as_bytes(),
                            b"v>",
                            &cell,
                            b"</",
                            prefix.as_bytes(),
                            b"v></",
                            prefix.as_bytes(),
                            b"c>",
                        ] {
                            at.out.extend_from_slice(bit);
                        }
                        return Ok(());
                    }
                    None => {
                        let text = String::from_utf8(cell).unwrap_or_default();
                        return self.texts(at, fill, row, vec![(0, text)]);
                    }
                }
            }
        }
        let mut texts = Vec::new();
        if !blank {
            self.items(fill, 0..fill.items.len(), scope, &mut texts)?;
        }
        debug_assert!(begin < head);
        self.texts(at, fill, row, texts)
    }

    /// The texts of a cell behind its attributes.
    fn texts(
        &mut self,
        at: &mut At<'_, '_>,
        fill: &Fill,
        row: u32,
        texts: Vec<(u32, String)>,
    ) -> Result<(), Error> {
        let prefix = at.sheet.prefix.as_str();
        let units: usize = texts
            .iter()
            .map(|(_, t)| {
                if t.len() > TEXT / 3 {
                    t.encode_utf16().count()
                } else {
                    t.len()
                }
            })
            .sum();
        if units > TEXT {
            return Err(Error::BadValue {
                row: row.into(),
                column: fill.column,
                wrong: Wrong::Long,
            });
        }
        let mut runs: Vec<(&[u8], String)> = Vec::new();
        for (run, text) in texts {
            let props = fill.runs.get(run as usize).map_or(&[][..], Vec::as_slice);
            match runs.last_mut() {
                Some((last, before)) if *last == props => before.push_str(&text),
                _ if text.is_empty() => {}
                _ => runs.push((props, text)),
            }
        }
        if runs.is_empty() {
            at.out.extend_from_slice(b"/>");
            return Ok(());
        }
        let out = &mut at.out;
        let mut put = |bits: &[&str]| {
            for bit in bits {
                out.extend_from_slice(bit.as_bytes());
            }
        };
        put(&[" t=\"inlineStr\"><", prefix, "is>"]);
        let only = runs.len() == 1 && runs.iter().all(|(p, _)| p.is_empty());
        for (props, text) in &runs {
            if !only {
                at.out.extend_from_slice(format!("<{prefix}r>").as_bytes());
                at.out.extend_from_slice(props);
            }
            at.out
                .extend_from_slice(format!("<{prefix}t xml:space=\"preserve\">").as_bytes());
            characters(text, &mut at.out);
            at.out.extend_from_slice(format!("</{prefix}t>").as_bytes());
            if !only {
                at.out.extend_from_slice(format!("</{prefix}r>").as_bytes());
            }
        }
        at.out
            .extend_from_slice(format!("</{prefix}is></{prefix}c>").as_bytes());
        Ok(())
    }

    fn items(
        &mut self,
        fill: &Fill,
        range: std::ops::Range<usize>,
        scope: &Scope<'_, 'd>,
        out: &mut Vec<(u32, String)>,
    ) -> Result<(), Error> {
        let mut at = range.start;
        while at < range.end
            && let Some(item) = fill.items.get(at)
        {
            at += 1;
            match item {
                Item::Text(run, text) => out.push((*run, text.clone())),
                Item::Mark(run, mark) => out.push((*run, self.words(*mark, scope)?)),
                Item::Section(mark, end) => {
                    let end = *end as usize;
                    let (times, list) = self.times(*mark, scope)?;
                    for n in 0..times {
                        self.repeat()?;
                        let inner = list.map(|l| scope.row(l, n));
                        self.items(fill, at..end, inner.as_ref().unwrap_or(scope), out)?;
                    }
                    at = end;
                }
            }
        }
        Ok(())
    }

    /// The text a mark stands for.
    fn words(&self, mark: u32, scope: &Scope<'_, 'd>) -> Result<String, Error> {
        match self.find(mark, scope) {
            Found::Nothing | Found::Data(Data::None) => Ok(String::new()),
            Found::Data(Data::Text(s) | Data::Value(s, _)) => Ok(s.replace("\r\n", "\n")),
            Found::Data(Data::Picture(_) | Data::Record(_) | Data::List(_)) | Found::Value(_) => {
                Err(self.bad(mark))
            }
        }
    }
}

/// What a value is in a cell.
#[derive(Clone, Copy)]
enum Typed {
    Nothing,
    Number,
    Bool,
    /// Which of the four looks shows it.
    Dated(u32),
    Bad(Wrong),
}

/// Writes a value as a workbook keeps it; None where that is a text.
fn typed(value: &Value<'_>, from_1904: bool, out: &mut Vec<u8>) -> Option<Typed> {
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

fn tag_name(bytes: &[u8], prefix: &str) -> String {
    let mut walk = Walk::default();
    while let Some(piece) = walk.next(bytes) {
        match piece {
            Token::Tag(span) => {
                return String::from_utf8_lossy(tag(bytes, span).name()).into_owned();
            }
            Token::End => break,
            Token::Text(_) | Token::Raw(_) | Token::Other(_) => {}
        }
    }
    format!("{prefix}worksheet")
}

const RELATIONS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
/// What a sheet has behind its drawing (ISO/IEC 29500-1 18.3.1.99).
const AFTER_DRAWING: [&[u8]; 9] = [
    b"legacyDrawing",
    b"legacyDrawingHF",
    b"drawingHF",
    b"picture",
    b"oleObjects",
    b"controls",
    b"webPublishItems",
    b"tableParts",
    b"extLst",
];

/// Puts pictures into a part with drawings, a new one if there is none.
pub(crate) fn draw(before: Option<Vec<u8>>, anchors: &[Anchor]) -> Vec<u8> {
    let space = "http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing";
    let mut out = before.unwrap_or_else(|| {
        format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<xdr:wsDr xmlns:xdr=\"{space}\"></xdr:wsDr>")
            .into_bytes()
    });
    let end = memchr::memrchr(b'<', &out).unwrap_or(out.len());
    let close = out.split_off(end);
    // Numbers of drawings already there are small; these stay clear of them.
    for (n, anchor) in anchors.iter().enumerate() {
        let id = 1_000_000 + n;
        let (width, height) = anchor.size;
        let text = format!(
            "<xdr:oneCellAnchor xmlns:xdr=\"{space}\" xmlns:a=\"{DRAWING}/main\"><xdr:from><xdr:col>{}</xdr:col><xdr:colOff>9525</xdr:colOff><xdr:row>{}</xdr:row><xdr:rowOff>9525</xdr:rowOff></xdr:from>\
             <xdr:ext cx=\"{width}\" cy=\"{height}\"/><xdr:pic><xdr:nvPicPr><xdr:cNvPr id=\"{id}\" name=\"Picture {id}\"/><xdr:cNvPicPr><a:picLocks noChangeAspect=\"1\"/></xdr:cNvPicPr></xdr:nvPicPr>{}\
             </xdr:pic><xdr:clientData/></xdr:oneCellAnchor>",
            anchor.column,
            anchor.row - 1,
            blip("xdr", &anchor.id, width, height),
        );
        out.extend_from_slice(text.as_bytes());
    }
    out.extend_from_slice(&close);
    out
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
