use std::cell::Cell as Once;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::Write;

use super::data::{Data, Found, Scope};
use super::mark::Act;
use super::marks::{Fault, Marks, Place};
use super::rows::{self, Block, Flat, Laid};
use super::word::DRAWING;
use super::{FULL, Render, blip};
use crate::book::{Styles, Typed, typed};
use crate::error::{Error, Limit, Wrong};
use crate::formula::{self, Area, Bit, End, Reach, Sums};
use crate::picture::Size;
use crate::read::column as column_of;
use crate::tree::{Piece as Token, Span, Tree, Walk, What, quoted, tag};
use crate::write::behind::{behind, is_among};
use crate::write::{LINKS, ROWS, TEXT, Value, characters, kept, letters};
use crate::xml::{Guide, Whose, digits};
use crate::zip::{self, key};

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
    formulas: Vec<Formula>,
    fills: Vec<Fill>,
    /// What stands behind the rows.
    tail: Tree,
    margins: Vec<(u32, Vec<Stretch>)>,
    prefix: String,
    /// Whether it gets any.
    pub pictured: bool,
    /// The part with its pictures, and whether it is there already.
    pub drawing: Option<(String, bool)>,
}

#[derive(Clone, Debug)]
struct Formula {
    bits: Vec<Bit>,
    /// The cells it fills together, for one that does.
    array: Option<Area>,
    row: u32,
    column: usize,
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
    /// How the rows of each sheet go together.
    grounds: Vec<Ground>,
    names: HashMap<String, usize>,
    /// The followers by the names of their parts.
    parts: HashMap<String, usize>,
    from_1904: bool,
}

/// How the rows of a sheet go together, and which cells of those that are repeated have something in them.
#[derive(Clone, Debug)]
pub(crate) struct Ground {
    block: Block,
    /// By column, from 1, and row.
    cells: Vec<(u32, u32)>,
    /// How many before each of them are sums others pass over.
    nested: Vec<u32>,
    /// By row and column, what stands right above lists and is more than a text: something to reckon with, or a mark.
    above: BTreeSet<(u32, u32)>,
}

/// A cell with something in it.
#[derive(Clone, Copy, Debug)]
struct Held {
    /// From 1.
    column: u32,
    row: u32,
    /// A sum that others pass over.
    nested: bool,
    /// Nothing but a text, without marks.
    text: bool,
}

impl Ground {
    fn new(mut block: Block, mut cells: Vec<Held>) -> Self {
        let mut rows = HashSet::new();
        block.each(&mut |b| {
            if b.each {
                rows.extend(b.first.saturating_sub(1)..b.begins());
            }
        });
        let firm = cells.iter().filter(|c| !c.text && rows.contains(&c.row));
        let above = firm.map(|c| (c.row, c.column)).collect();
        cells.retain(|c| !block.chain((c.row, c.row)).is_empty());
        cells.sort_unstable_by_key(|c| (c.column, c.row));
        let mut before = 0;
        let nested = cells.iter().map(|c| {
            before += u32::from(c.nested);
            before - u32::from(c.nested)
        });
        let mut nested: Vec<u32> = nested.collect();
        nested.push(before);
        Self {
            block,
            cells: cells.into_iter().map(|c| (c.column, c.row)).collect(),
            nested,
            above,
        }
    }

    pub fn moves(&self) -> bool {
        self.block.moves()
    }

    /// Whether anything in these columns stands in one of these rows, with or without sums others pass over.
    fn holds(&self, columns: (u32, u32), rows: (u32, u32), nested: bool) -> bool {
        let mut column = columns.0;
        loop {
            let from = self.cells.partition_point(|c| *c < (column, rows.0));
            let Some(next) = self.cells.get(from).filter(|c| c.0 <= columns.1) else {
                return false;
            };
            if next.0 > column {
                column = next.0;
                continue;
            }
            let to = self.cells.partition_point(|c| *c <= (column, rows.1));
            let sums = |n: usize| self.nested.get(n).copied().unwrap_or(0) as usize;
            let passed = if nested { 0 } else { sums(to) - sums(from) };
            if to - from > passed {
                return true;
            }
            column += 1;
        }
    }
}

/// Which columns the formulas of a row take from, in that row and the one before.
struct Leans {
    from: BTreeMap<u32, Vec<(u32, u32)>>,
    /// How many more may be looked at.
    left: usize,
}

impl Leans {
    /// Whether what stands in one of these columns depends on a cell of the row. None where that takes too long to find out.
    fn on(&mut self, columns: (u32, u32), column: u32) -> Option<bool> {
        let mut open = vec![columns];
        let mut seen = HashSet::new();
        while let Some((from, to)) = open.pop() {
            if (from..=to).contains(&column) {
                return Some(true);
            }
            for (next, more) in self.from.range(from..=to) {
                self.left = self.left.checked_sub(1)?;
                if seen.insert(*next) {
                    open.extend(more);
                }
            }
        }
        Some(false)
    }
}

/// Finds out which rows of lists a place in a formula means. `own` are the blocks the formula is in, if the place is in the same sheet, and
/// `on` says whether what stands in some columns of its row depends on it. False where that cannot be said.
///
/// The row above a list may be meant as it stands, as the head of a group is, or as the line before. It is the line before for a formula that
/// goes on from itself, by one step (a balance in D: `=D4+C5`) or by several (opened with `=E4`, closed in E with `=D5+C5`). It is the row
/// above if something to reckon with stands there. Of a mere text nobody can tell.
fn reach(
    ground: &Ground,
    own: &[&Block],
    on: &mut dyn FnMut((u32, u32)) -> Option<bool>,
    area: &mut Area,
) -> bool {
    let mut own = own;
    if let Some(at) = own.iter().rposition(|b| b.each)
        && let Some(list) = own.get(at)
    {
        let begins = list.begins();
        // The row above the list, or what stood between and only had marks.
        let above = |row: u32| row + 1 >= list.first && row < begins;
        let inside = |row: u32| (begins..=list.last).contains(&row);
        let [_, first, _, last] = area.fixed;
        let (from, to) = area.rows;
        if above(to) && !first && !last {
            let columns = area.columns.unwrap_or((1, COLUMNS));
            match on(columns) {
                Some(true) => {
                    area.reach = Reach::Runs(End::Before, End::Before);
                    return above(from);
                }
                Some(false) => {}
                None => return false,
            }
            let there = |row| {
                ground
                    .above
                    .range((row, columns.0)..=(row, columns.1))
                    .next()
            };
            if !(from.max(list.first - 1)..=to).any(|row| there(row).is_some()) {
                return false;
            }
        } else if first && !last {
            // From a fixed row on: it grows from row to row.
            let from = if inside(from) { End::First } else { End::Own };
            let to = if above(to) { End::Before } else { End::Own };
            if (from, to) != (End::Own, End::Own) && (to == End::Before || inside(area.rows.1)) {
                area.reach = Reach::Runs(from, to);
                return true;
            }
        } else if first && last {
            if inside(from) && inside(to) {
                area.all = true;
                own = own.get(..at).unwrap_or_default();
            }
        } else if area.range && above(from) && !first {
            return false;
        }
    }
    if area.sums == Sums::No {
        return true;
    }
    let chain = ground.block.chain(area.rows);
    let shared = chain.iter().zip(own).take_while(|(a, b)| a.id == b.id);
    let mut chain = chain.iter().skip(shared.count());
    let Some(list) = chain.find(|b| b.each) else {
        return true;
    };
    let columns = area.columns.unwrap_or((1, u32::MAX - 1));
    let (from, to) = area.rows;
    let between = [(list.first, from - 1), (to + 1, list.last)]
        .into_iter()
        .any(|rows| rows.0 <= rows.1 && ground.holds(columns, rows, area.sums != Sums::Nested));
    match area.sums {
        Sums::Many | Sums::Nested if between => area.reach = Reach::Apart,
        Sums::Many | Sums::Nested | Sums::No => {}
        Sums::One => return !between,
        Sums::Blank => return from <= list.begins() && to >= list.ends(),
    }
    true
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
    let mut guide = Guide::new(Whose::Same);
    let mut n = 0;
    let mut from = 0;
    std::str::from_utf8(&bytes).ok()?;
    loop {
        let start = walk.at;
        match walk.own(&bytes, &mut guide)? {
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
                        let tree = Tree::part(inside.to_vec(), &guide)?;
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
    guide: Guide,
    last: u32,
}

impl Lines {
    /// False behind the last row.
    fn next(&mut self, bytes: &[u8], line: &mut Line) -> Option<bool> {
        line.cells.clear();
        loop {
            match self.walk.own(bytes, &mut self.guide)? {
                Token::Tag(span) => {
                    let t = tag(bytes, span);
                    if t.local() == b"sheetData" && t.closes() {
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
            let Token::Tag(span) = self.walk.own(bytes, &mut self.guide)? else {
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
                        cell.column = column_of(r, line.number)?;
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
            let Token::Tag(span) = self.walk.own(bytes, &mut self.guide)? else {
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
    /// Cells with something in them, from the row above the first with marks on.
    cells: Vec<Held>,
    formulas: bool,
    first: usize,
    /// What the prefixes of the sheet stand for where its rows begin.
    guide: Guide,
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
    let mut guide = Guide::new(Whose::Same);
    guide.apart = true;
    let from = loop {
        match walk.own(bytes, &mut guide)? {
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
        cells: Vec::new(),
        formulas: false,
        first,
        guide: Guide::default(),
        raw,
    };
    let bytes = &draft.raw.bytes;
    if tag(bytes, from).empty() {
        return Some(draft);
    }
    draft.guide = guide.clone();
    let mut lines = Lines {
        walk,
        guide,
        last: 0,
    };
    let mut line = Line::default();
    // Rows with marks, and how many of their cells hold something else.
    let mut others: HashMap<u32, usize> = HashMap::new();
    while lines.next(bytes, &mut line)? {
        let before = draft.fills.len();
        let mut filled = 0;
        let known = draft.cells.len();
        for cell in &line.cells {
            let mut held = Held {
                column: cell.column as u32 + 1,
                row: line.number,
                nested: false,
                text: false,
            };
            let place = || Place::Cell {
                sheet: draft.raw.name.clone(),
                row: line.number,
                column: cell.column,
            };
            if let Some((_, text)) = cell.formula {
                draft.formulas = true;
                filled += 1;
                let text = text.of(bytes);
                if memchr::memmem::find(text, b"{{").is_some() {
                    marks.problem(Fault::Misplaced, &plain(text)?, place());
                }
                let nested = text.len() > 5 && formula::nested(&plain(text)?);
                draft.cells.push(Held { nested, ..held });
                continue;
            }
            let t = tag(bytes, cell.tag);
            let own;
            let tree = match (t.get(b"t"), cell.value, cell.inline) {
                (Some(b"s"), Some(value), _) => {
                    filled += 1;
                    digits(value.of(bytes).trim_ascii()).and_then(|n| texts.get(&n))
                }
                (Some(b"str"), Some(value), _) => {
                    filled += 1;
                    let text = [b"<t>", value.of(bytes), b"</t>"].concat();
                    own = Tree::parse(text)?;
                    Some(&own)
                }
                (Some(b"inlineStr"), _, Some(inline)) | (_, None, Some(inline)) => {
                    filled += 1;
                    let mut guide = lines.guide.clone();
                    guide.apart = false;
                    own = Tree::part(inline.of(bytes).to_vec(), &guide)?;
                    Some(&own)
                }
                (_, value, _) => {
                    filled += usize::from(value.is_some());
                    None
                }
            };
            if cell.value.is_some() || cell.inline.is_some() {
                held.text = matches!(t.get(b"t"), Some(b"s" | b"str" | b"inlineStr"));
                draft.cells.push(held);
            }
            let Some(tree) = tree else { continue };
            let runs = runs(tree)?;
            // The same text may stand in every cell of a sheet, and each is kept with its own marks.
            let length: usize = runs.iter().map(|r| r.text.len() + r.props.len()).sum();
            if length > marks.left {
                marks.full = true;
                return None;
            }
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
                marks.left -= length;
                fill.runs = runs.into_iter().map(|r| r.props).collect();
                draft.fills.push(fill);
                draft.cells.pop();
                filled -= 1;
            }
        }
        if draft.fills.len() > before {
            others.insert(line.number, filled);
        } else if draft.fills.is_empty() {
            draft.cells.drain(..known);
        }
    }
    draft.end = lines.walk.at;
    draft.sections(marks, &others);
    Some(draft)
}

/// Takes the text of a cell apart at its marks. False where it has none.
fn items(runs: &[Run], fill: &mut Fill, marks: &mut Marks, place: &dyn Fn() -> Place) -> bool {
    let all: String = runs.iter().map(|r| r.text.as_str()).collect();
    if !all.contains("{{") {
        return false;
    }
    let found = marks.take(&all, place);
    let mut from = 0;
    // Marks and runs are both in order: those that ended before this run are done with.
    let mut done = 0;
    for (n, run) in runs.iter().enumerate() {
        let n = n as u32;
        let to = from + run.text.len();
        let mut at = from;
        while found.get(done).is_some_and(|(spot, _)| spot.end <= from) {
            done += 1;
        }
        for (spot, id) in found.iter().skip(done).take_while(|(s, _)| s.start < to) {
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

    /// Takes out how its rows go together, which all sheets have to know of each other.
    pub fn ground(&mut self) -> Ground {
        for fill in &self.fills {
            let blank = |i: &Item| matches!(i, Item::Text(_, t) if t.trim().is_empty());
            if !fill.items.iter().all(blank) {
                self.cells.push(Held {
                    column: fill.column as u32 + 1,
                    row: fill.row,
                    nested: false,
                    text: fill.items.iter().all(|i| matches!(i, Item::Text(..))),
                });
            }
        }
        let block = std::mem::replace(&mut self.block, Block::sheet());
        Ground::new(block, std::mem::take(&mut self.cells))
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
        let mut within = HashSet::new();
        for (open, close) in marks.pair(self.first) {
            let (Some(a), Some(b)) = (home.get(&open), home.get(&close)) else {
                continue;
            };
            if a == b {
                within.extend([open, close]);
                continue;
            }
            let row = |n: &usize| self.fills.get(*n).map_or(0, |f| f.row);
            let block = Block {
                mark: Some(open),
                each: marks.act(open) == Some(Act::Each),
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
            let from = self.fills.partition_point(|f| f.row < row);
            let here = self.fills.iter().skip(from);
            let empty = here.take_while(|f| f.row == row).all(|f| {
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
            let from = self.fills.partition_point(|f| f.row < area.rows.0);
            let heads = self.fills.iter().skip(from).take_while(|f| f.row < first);
            for fill in heads {
                if (columns.0..=columns.1).contains(&(fill.column as u32 + 1)) {
                    // Excel wants these names to be the same in the table and in the cells.
                    for item in &fill.items {
                        if let Item::Mark(_, mark) | Item::Section(mark, _) = item {
                            marks.wrong(Fault::Misplaced, *mark);
                        }
                    }
                }
            }
            let rows = (area.rows.0, first.max(last));
            self.block.each_in(rows, &mut |block| {
                if block.first < first {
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
        book: &Book,
        styles: &mut Styles,
        marks: &mut Marks,
    ) -> Result<Sheet, Broken> {
        let part = self.raw.part.clone();
        self.finish_of(book, styles, marks).ok_or(part)
    }

    fn finish_of(self, book: &Book, styles: &mut Styles, marks: &mut Marks) -> Option<Sheet> {
        let ground = book.grounds.get(book.sheets.len())?;
        // Rows above the first that is repeated stay where they are.
        let still = ground.block.kids.first().map_or(ROWS, |k| k.first - 1);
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
            book,
            ground,
            marks,
            shared: HashMap::new(),
            fill: 0,
            heights: Vec::new(),
            own: Vec::new(),
            leans: None,
        };
        if !empty {
            let mut lines = Lines {
                walk: Walk { at: inside },
                guide: self.guide,
                last: 0,
            };
            let mut line = Line::default();
            while lines.next(build.bytes, &mut line)? {
                build.line(&line, line.number > still)?;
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
    fn nest(&mut self, marks: &Marks, within: &HashSet<u32>) {
        let mut open: Vec<usize> = Vec::new();
        let mut items: Vec<Item> = Vec::new();
        for item in std::mem::take(&mut self.items) {
            let Item::Mark(_, mark) = item else {
                items.push(item);
                continue;
            };
            match marks.act(mark) {
                Some(Act::Each | Act::If | Act::Unless) => {
                    if within.contains(&mark) {
                        open.push(items.len());
                        items.push(Item::Section(mark, 0));
                    }
                }
                Some(Act::End) => {
                    if within.contains(&mark)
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

type Shared = HashMap<u32, (Vec<Bit>, u32, usize)>;

/// `above` is the row above the list that the row is in.
fn leans_of(line: &Line, above: u32, bytes: &[u8], shared: &Shared) -> Leans {
    let mut from = BTreeMap::new();
    for cell in &line.cells {
        let Some((first, inside)) = cell.formula else {
            continue;
        };
        let text = plain(inside.of(bytes)).unwrap_or_default();
        let mut bits = formula::parse(&text, &|_| Some(usize::MAX));
        if text.trim().is_empty()
            && let Some(id) = tag(bytes, first).number(b"si")
            && let Some((master, row, column)) = shared.get(&id)
        {
            let down = i64::from(line.number) - i64::from(*row);
            bits = formula::shared(master, down, cell.column as i64 - *column as i64);
        }
        let near = |a: &Area| a.of.is_none() && a.rows.0 <= line.number && a.rows.1 >= above;
        let columns = bits.iter().filter_map(|bit| match bit {
            Bit::Area(area) if near(area) => Some(area.columns.unwrap_or((1, COLUMNS))),
            Bit::Area(_) | Bit::Text(_) | Bit::Columns(_) => None,
        });
        from.insert(cell.column as u32 + 1, columns.collect::<Vec<_>>());
    }
    let left = 1000 + 100 * from.len();
    Leans { from, left }
}

struct Builder<'b> {
    bytes: &'b mut Vec<u8>,
    sheet: &'b mut Sheet,
    book: &'b Book,
    ground: &'b Ground,
    marks: &'b mut Marks,
    shared: Shared,
    fill: usize,
    heights: Vec<(u32, f64)>,
    /// The blocks the row is in.
    own: Vec<&'b Block>,
    /// What its formulas take from; only looked for where it matters.
    leans: Option<Leans>,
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
            self.heights.push((line.number, height));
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
        self.own = self.ground.block.chain((line.number, line.number));
        self.leans = None;
        let prefix = self.sheet.prefix.clone();
        // A row whose height nobody chose gets the one its new text needs.
        let loose = fills && !t.yes(b"customHeight", false);
        let without: &[&[u8]] = if loose { &[b"r", b"ht"] } else { &[b"r"] };
        let rest = self.rest(line.tag, without);
        self.add(format!("<{prefix}row r=\"").as_bytes());
        self.sheet.pieces.push(Piece::Row);
        self.add(&[b"\"", rest.as_slice(), b">"].concat());
        for cell in &line.cells {
            self.cell(line, cell)?;
        }
        self.add(format!("</{prefix}row>").as_bytes());
        let to = self.sheet.pieces.len() as u32;
        self.sheet.rows.last_mut()?.to = to;
        Some(())
    }

    fn cell(&mut self, line: &Line, cell: &Cell) -> Option<()> {
        let row = line.number;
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
        self.formula(line, cell.column, first, text)?;
        self.add(format!("</{prefix}c>").as_bytes());
        Some(())
    }

    /// Writes a formula without the value it had: that was the one of the template.
    fn formula(&mut self, line: &Line, column: usize, first: Span, inside: Span) -> Option<()> {
        let row = line.number;
        let prefix = self.sheet.prefix.clone();
        let close = format!("</{prefix}f>");
        if !self.book.moves() {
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
        let mut bits = formula::parse(&text, &|name| self.book.sheet(name));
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
        // One that others share is short in the file, and written out for each.
        let length: usize = bits
            .iter()
            .map(|b| {
                if let Bit::Text(t) = b {
                    t.len() + 24
                } else {
                    120
                }
            })
            .sum();
        if length > self.marks.left {
            self.marks.full = true;
            return None;
        }
        self.marks.left -= length;
        let grounds = &self.book.grounds;
        let of = |area: &Area| area.of.map_or(Some(self.ground), |n| grounds.get(n));
        let here = self.book.sheets.len();
        let list = self.own.iter().rfind(|b| b.each);
        let above = list.map_or(row, |b| b.first.saturating_sub(1));
        for bit in &mut bits {
            let Bit::Area(area) = bit else { continue };
            let own = area.of.is_none_or(|n| n == here);
            let own = if own { self.own.as_slice() } else { &[] };
            let mut on = |columns| {
                let leans = &mut self.leans;
                let leans =
                    leans.get_or_insert_with(|| leans_of(line, above, self.bytes, &self.shared));
                leans.on(columns, column as u32 + 1)
            };
            let known = of(area).is_none_or(|g| reach(g, own, &mut on, area));
            if !known {
                let place = Place::Cell {
                    sheet: self.sheet.name.clone(),
                    row,
                    column,
                };
                self.marks.problem(Fault::Unclear, &area.written(), place);
            }
        }
        let bits = formula::settle(bits, &|area| of(area).is_some_and(Ground::moves));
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
        self.sheet.formulas.push(Formula {
            bits,
            array,
            row,
            column,
        });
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
            let place = || Place::Margin {
                sheet: self.name.clone(),
            };
            for (spot, mark) in marks.take(&text, &place) {
                if marks.act(mark) != Some(Act::Text) {
                    marks.wrong(Fault::Misplaced, mark);
                }
                bits.push(Stretch::Text(text.get(at..spot.start)?.to_owned()));
                bits.push(Stretch::Mark(mark));
                at = spot.end;
            }
            if !bits.is_empty() {
                bits.push(Stretch::Text(text.get(at..)?.to_owned()));
                self.margins.push((id, bits));
            }
        }
        Some(())
    }

    /// How much room each picture has: its cell, or all cells made one with it.
    fn pictures(&mut self, marks: &mut Marks, heights: &[(u32, f64)]) {
        let mut any = false;
        let pictures = |fill: &Fill, marks: &Marks| {
            fill.items.iter().any(
                |i| matches!(i, Item::Mark(_, m) if matches!(marks.act(*m), Some(Act::Picture(_)))),
            )
        };
        let mut usual = (64.0, 15.0);
        // How much wider than usual all columns up to one are, together.
        let mut widths: Vec<(u32, f64)> = Vec::new();
        let mut said = 0;
        let mut walk = Walk::default();
        let mut guide = Guide::new(Whose::Same);
        guide.apart = true;
        while let Some(piece) = walk.own(&self.bytes, &mut guide) {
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
                        // They come in their order, and there are not more.
                        for column in from.max(said + 1)..=to.min(16_384) {
                            widths.push((column, width * 7.0));
                            said = column;
                        }
                    }
                }
                b"sheetData" => break,
                _ => {}
            }
        }
        let (widths, heights) = (sums(&widths, usual.0), sums(heights, usual.1));
        let mut merged: HashMap<(u32, u32), Area> = HashMap::new();
        let all = self.tail.child(0, b"mergeCells");
        for id in all.into_iter().flat_map(|m| self.tail.elements(m)) {
            let area = self.tail.tag(id).text(b"ref");
            if let Some(area) = area.and_then(|a| Area::parse(&a))
                && let Some(columns) = area.columns
            {
                merged.entry((columns.0, area.rows.0)).or_insert(area);
            }
        }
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
                .get(&(column, fill.row))
                .map_or(((column, column), (fill.row, fill.row)), |a| {
                    (a.columns.unwrap_or((column, column)), a.rows)
                });
            let width = together(&widths, usual.0, columns);
            let height = together(&heights, usual.1, rows);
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

/// How much more than usual there is up to each of some rows or columns, which come in their order.
fn sums(sizes: &[(u32, f64)], usual: f64) -> Vec<(u32, f64)> {
    let mut more = 0.0;
    let all = sizes.iter().map(|(n, size)| {
        more += size - usual;
        (*n, more)
    });
    all.collect()
}

/// How large some rows or columns are together.
fn together(sums: &[(u32, f64)], usual: f64, (first, last): (u32, u32)) -> f64 {
    let up_to = |n: u32| {
        let at = sums.partition_point(|(of, _)| *of <= n);
        let last = at.checked_sub(1).and_then(|at| sums.get(at));
        last.map_or(0.0, |(_, more)| *more)
    };
    f64::from(last.saturating_sub(first) + 1) * usual + up_to(last) - up_to(first - 1)
}

impl Book {
    /// One whose sheets have these names and go together so.
    pub fn new(names: &[String], grounds: Vec<Ground>, from_1904: bool) -> Self {
        let mut book = Self {
            from_1904,
            grounds,
            ..Self::default()
        };
        for (n, name) in names.iter().enumerate() {
            book.names.entry(name.to_lowercase()).or_insert(n);
        }
        book
    }

    pub fn moves(&self) -> bool {
        self.grounds.iter().any(Ground::moves)
    }

    /// Takes in a part that follows the rows of a sheet, or of all of them.
    pub fn follow(
        &mut self,
        part: &str,
        kind: Follows,
        sheet: Option<usize>,
        bytes: Vec<u8>,
    ) -> Option<()> {
        self.parts.insert(key(part), self.followers.len());
        self.followers.push(Follower {
            kind,
            sheet,
            tree: Tree::parse(bytes)?,
        });
        Some(())
    }

    pub fn follower(&self, part: &str) -> Option<&Follower> {
        self.followers.get(*self.parts.get(&key(part))?)
    }

    pub fn shapes(&mut self, sheet: usize, bytes: Vec<u8>) -> Option<()> {
        self.shapes.push(Shapes {
            sheet,
            text: String::from_utf8(bytes).ok()?,
        });
        Some(())
    }

    fn sheet(&self, name: &str) -> Option<usize> {
        self.names.get(&name.to_lowercase()).copied()
    }
}

/// Where all rows of a workbook are now.
pub(crate) struct Moved<'b> {
    book: &'b Book,
    laid: &'b [Laid],
    flat: Vec<Flat<'b>>,
    /// Whether a formula became longer than one may be.
    long: Once<bool>,
    /// Letters that the places behind the rows of a sheet may still take.
    left: Once<u64>,
}

/// Where a formula stands in the template, and in which copy of its row.
#[derive(Clone, Copy, Default)]
struct Here<'p> {
    sheet: Option<usize>,
    path: &'p rows::Path,
    row: u32,
    /// Which step of the path is the innermost list, and where that begins.
    list: Option<(usize, u32)>,
}

/// Columns of a sheet.
const COLUMNS: u32 = 16_384;
/// Letters a formula may have (Excel's own limit).
const FORMULA: usize = 8192;
/// Places a function takes one behind the other. More go into it in brackets, so many in each.
const PLACES: usize = 200;
/// Places a rule may be for one by one.
const RULED: usize = 4000;

impl<'b> Moved<'b> {
    pub fn new(book: &'b Book, laid: &'b [Laid]) -> Self {
        let flat = book.grounds.iter().zip(laid).map(|(ground, laid)| {
            let mut flat = Flat::new();
            rows::flat(laid, &ground.block, &mut flat);
            flat
        });
        Self {
            book,
            laid,
            flat: flat.collect(),
            long: Once::new(false),
            left: Once::new(u64::MAX),
        }
    }

    /// Whether a formula outside the cells became longer than one may be.
    pub fn too_long(&self) -> bool {
        self.long.get()
    }

    fn of(&self, sheet: usize) -> Option<(&'b Laid, &'b Block, &Flat<'b>)> {
        let block = &self.book.grounds.get(sheet)?.block;
        Some((self.laid.get(sheet)?, block, self.flat.get(sheet)?))
    }

    /// The copies a place is seen from.
    fn path<'p>(area: &Area, here: &Here<'p>) -> &'p rows::Path {
        if area.of.is_some() && area.of != here.sheet {
            return &[];
        }
        match here.list {
            Some((at, _)) if area.all => here.path.get(..at).unwrap_or_default(),
            _ => here.path,
        }
    }

    /// Where a place named in a sheet is now; for a range none of whose rows is left, an empty place if `adds` says it may be.
    fn place(&self, area: &Area, here: &Here<'_>, adds: bool) -> Option<Area> {
        let (laid, block, _) = self.of(area.of.or(here.sheet)?)?;
        let found = match area.reach {
            Reach::Runs(from, to) => {
                let end = |row, which, pick| self.end(laid, block, (row, which, pick), here);
                let from = end(area.rows.0, from, rows::Pick::First);
                let to = end(area.rows.1, to, rows::Pick::Last);
                let rows = from.zip(to).filter(|(from, to)| from <= to);
                rows.map(|rows| area.at(rows))
            }
            Reach::Whole | Reach::Apart => rows::area(laid, block, area, Self::path(area, here)),
        };
        if found.is_none() && (area.sums != Sums::No || adds) {
            // The last row of a sheet is as good as always empty.
            return Some(area.at((ROWS, ROWS)));
        }
        found
    }

    /// The first or last row of a place in the list the formula itself is in.
    fn end(
        &self,
        laid: &Laid,
        block: &Block,
        (row, which, pick): (u32, End, rows::Pick),
        here: &Here<'_>,
    ) -> Option<u32> {
        let find = |row, pick, path: &rows::Path| rows::find(laid, block, row, pick, path);
        let Some((at, begins)) = here.list.filter(|_| which != End::Own) else {
            return find(row, pick, here.path);
        };
        let mut path = here.path.get(..=at)?.to_vec();
        let copy = path.last()?.1;
        let set = |path: &mut Vec<(u32, u32)>, n: u32| {
            if let Some(last) = path.last_mut() {
                last.1 = n;
            }
        };
        if which == End::First {
            set(&mut path, 0);
            return find(row, pick, &path);
        }
        // The same formula in the row before; there may be some that were left out.
        for before in (0..copy).rev() {
            set(&mut path, before);
            if let Some(row) = find(here.row, rows::Pick::One, &path) {
                return Some(row);
            }
        }
        set(&mut path, 0);
        find(begins, rows::Pick::First, &path)?
            .checked_sub(1)
            .filter(|row| *row > 0)
    }

    /// Names the copies of a place one by one where others stand between them, such as the sums of groups: they are not to be added again.
    fn apart(&self, area: &Area, here: &Here<'_>, out: &mut String) {
        let Some(of) = area.of.or(here.sheet).and_then(|n| self.of(n)) else {
            return;
        };
        let mut all = Vec::new();
        rows::copies(of, area.rows, Self::path(area, here), true, &mut |rows| {
            all.push(area.at(rows));
            // More than so many no formula has room for.
            all.len() < FORMULA / 3
        });
        if all.is_empty() {
            all.push(area.at((ROWS, ROWS)));
        }
        let several = all.len() > PLACES;
        for (n, some) in all.chunks(PLACES).enumerate() {
            out.push_str(if n > 0 { "," } else { "" });
            out.push_str(if several { "(" } else { "" });
            for (n, place) in some.iter().enumerate() {
                out.push_str(if n > 0 { "," } else { "" });
                place.write(out);
            }
            out.push_str(if several { ")" } else { "" });
        }
    }

    fn formula(&self, bits: &[Bit], here: &Here<'_>, adds: bool, out: &mut String) {
        for bit in bits {
            match bit {
                Bit::Text(text) => out.push_str(text),
                Bit::Columns(whole) => out.push_str(&whole.written()),
                Bit::Area(area) if area.reach == Reach::Apart => self.apart(area, here, out),
                Bit::Area(area) => match self.place(area, here, adds) {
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
        // It is refused already.
        if self.long.get() {
            return out;
        }
        let mut bits = formula::parse(text, &|name| self.book.sheet(name));
        for bit in &mut bits {
            if let Bit::Area(area) = bit
                && let Some(ground) = area.of.or(sheet).and_then(|n| self.book.grounds.get(n))
            {
                reach(ground, &[], &mut |_| Some(false), area);
            }
        }
        let here = Here {
            sheet,
            ..Here::default()
        };
        self.formula(&bits, &here, adds, &mut out);
        if out.len() > FORMULA && out.encode_utf16().count() > FORMULA {
            self.long.set(true);
        }
        out
    }

    fn formula_of(&self, tree: &mut Tree, id: u32, sheet: Option<usize>, adds: bool) {
        if let Some(text) = tree.text(id) {
            let text = self.text(&text, sheet, adds);
            tree.set_text(id, &text);
        }
    }

    fn whole(&self, place: &str, sheet: usize) -> Option<String> {
        let mut area = Area::parse(place)?;
        let range = std::mem::replace(&mut area.range, true);
        let (laid, block, _) = self.of(sheet)?;
        let mut found = rows::area(laid, block, &area, &[])?;
        found.range = range || found.rows.0 != found.rows.1;
        Some(found.written())
    }

    /// Goes through the copies of a place, until `out` says that it is enough.
    fn copies(&self, place: &str, sheet: usize, joined: bool, out: &mut dyn FnMut(Area) -> bool) {
        if let (Some(area), Some(of)) = (Area::parse(place), self.of(sheet)) {
            rows::copies(of, area.rows, &[], joined, &mut |rows| out(area.at(rows)));
        }
    }

    /// Several places, one behind the other; none where nothing is left of them.
    fn several(&self, places: &str, sheet: usize) -> Option<String> {
        let mut out = String::new();
        for place in places.split_whitespace() {
            let mut all = Vec::new();
            self.copies(place, sheet, true, &mut |area| {
                all.push(area);
                self.left.set(self.left.get().saturating_sub(4));
                all.len() <= RULED && self.left.get() > 0
            });
            // Then all between the first and the last.
            if all.len() > RULED {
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
        let (laid, block, _) = self.of(sheet)?;
        rows::find(laid, block, row.checked_add(1)?, pick, &[]).map(|r| r.max(1) - 1)
    }

    /// What stands behind the rows of a sheet; `left` are the bytes that may still be written.
    fn tail(&self, n: usize, tree: &mut Tree, left: u64) -> Result<(), Error> {
        self.left.set(left);
        for id in tree.elements(0).collect::<Vec<_>>() {
            match tree.local(id) {
                b"mergeCells" | b"hyperlinks" => {
                    let merges = tree.local(id) == b"mergeCells";
                    let mut kids = Vec::new();
                    let mut bytes = 0;
                    for kid in tree.elements(id).collect::<Vec<_>>() {
                        let place = tree.tag(kid).text(b"ref").unwrap_or_default();
                        let each = tree.tag(kid).0.len() as u64;
                        self.copies(&place, n, false, &mut |area| {
                            if merges && !area.range {
                                return true;
                            }
                            let copy = tree.copy(kid);
                            tree.set(copy, "ref", &area.written());
                            kids.push(copy);
                            bytes += each;
                            bytes <= left && (merges || kids.len() < LINKS)
                        });
                        if bytes > left {
                            return Err(Error::TooLarge(Limit::Output));
                        }
                    }
                    if !merges {
                        kids.truncate(LINKS);
                    }
                    Self::count(tree, id, &kids);
                }
                b"rowBreaks" => {
                    let mut kids = Vec::new();
                    for kid in tree.elements(id).collect::<Vec<_>>() {
                        let row = tree.tag(kid).number(b"id").unwrap_or(0);
                        let found = self.of(n).and_then(|(laid, block, _)| {
                            rows::find(laid, block, row.max(1), rows::Pick::Last, &[])
                        });
                        if let Some(row) = found.filter(|r| *r > 0) {
                            tree.set(kid, "id", &row.to_string());
                            kids.push(kid);
                        }
                    }
                    if tree.tag(id).get(b"manualBreakCount").is_some() {
                        tree.set(id, "manualBreakCount", &kids.len().to_string());
                    }
                    Self::count(tree, id, &kids);
                }
                _ => self.rules(n, tree, id),
            }
        }
        if self.left.get() == 0 {
            return Err(Error::TooLarge(Limit::Output));
        }
        Ok(())
    }

    fn count(tree: &mut Tree, id: u32, kids: &[u32]) {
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
        let mut lists = BTreeSet::new();
        for id in gone {
            let up = tree.up(id);
            tree.remove(id);
            if up != 0 && id != top && LISTS.contains(&tree.local(up)) {
                lists.insert(up);
            }
        }
        for id in lists {
            let left = tree.elements(id).count();
            if left == 0 {
                tree.remove(id);
            } else if tree.tag(id).get(b"count").is_some() {
                tree.set(id, "count", &left.to_string());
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
                    let here = Here {
                        sheet: Some(n),
                        ..Here::default()
                    };
                    let to = Area::parse(&place).and_then(|a| self.place(&a, &here, false));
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

/// What only holds rules for places, and is not there without one.
const LISTS: [&[u8]; 5] = [
    b"dataValidations",
    b"conditionalFormattings",
    b"ignoredErrors",
    b"protectedRanges",
    b"sparklines",
];

/// Where a sheet is being written, and what it is for.
struct At<'a, 'b> {
    moved: &'a Moved<'b>,
    n: usize,
    sheet: &'b Sheet,
    anchors: Vec<Anchor>,
    out: Vec<u8>,
    /// The copies the row being written is in, which of them is the innermost list, and where that begins in the template.
    path: Vec<(u32, u32)>,
    list: Option<(usize, u32)>,
}

impl At<'_, '_> {
    fn here(&self, formula: &Formula) -> Here<'_> {
        Here {
            sheet: Some(self.n),
            path: &self.path,
            row: formula.row,
            list: self.list,
        }
    }
}

/// Whether a formula that is ready for XML is as long as one may be.
fn fits(formula: &str) -> bool {
    let mut text = String::new();
    crate::xml::unescape(formula.as_bytes(), &mut text);
    text.encode_utf16().count() <= FORMULA
}

/// Letters a header or footer may have.
const MARGIN: usize = 255;

/// Puts more into a header or footer. What stands before may end in an instruction that more digits or letters would be taken for a part of.
fn margin(text: &mut String, more: &str) {
    let before = text.trim_end_matches(|c: char| c.is_ascii_digit());
    let signs = before.len() - before.trim_end_matches('&').len();
    if signs % 2 == 1 && !more.is_empty() {
        if before.len() == text.len() {
            // Alone it is no instruction, but a sign somebody forgot to write twice.
            text.push('&');
        } else if more.starts_with(|c: char| c.is_ascii_digit()) {
            text.push(' ');
        }
    }
    text.push_str(more);
}

impl<'d> Render<'d> {
    /// Finds out where the rows of all sheets go.
    pub(super) fn laid(&mut self, book: &Book, scope: &Scope<'_, 'd>) -> Result<Vec<Laid>, Error> {
        let all = book.grounds.iter();
        all.map(|ground| Ok(self.lay(&ground.block, 1, scope)?.0))
            .collect()
    }

    /// Writes a sheet into the archive and gives the pictures that belong over it.
    pub(super) fn sheet<W: Write>(
        &mut self,
        zip: &mut zip::Writer<W>,
        moved: &Moved<'_>,
        n: usize,
        scope: &Scope<'_, 'd>,
    ) -> Result<Vec<Anchor>, Error> {
        let (Some(sheet), Some((laid, block, _))) = (moved.book.sheets.get(n), moved.of(n)) else {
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
            path: Vec::new(),
            list: None,
        };
        at.out.clear();
        at.out.extend_from_slice(sheet.head.of(&sheet.bytes));
        at.out
            .extend_from_slice(format!("<{prefix}sheetData>").as_bytes());
        self.block(zip, &mut at, block, laid, scope, false)?;
        let At {
            mut out, anchors, ..
        } = at;
        out.extend_from_slice(format!("</{prefix}sheetData>").as_bytes());
        let mut tail = sheet.tail.clone();
        if moved.book.moves() {
            moved.tail(n, &mut tail, self.left)?;
        }
        for (id, bits) in &sheet.margins {
            let mut text = String::new();
            for bit in bits {
                match bit {
                    Stretch::Text(more) => margin(&mut text, more),
                    // A single & begins an instruction there.
                    Stretch::Mark(mark) => {
                        margin(&mut text, &self.words(*mark, scope)?.replace('&', "&&"));
                        if text.encode_utf16().count() > MARGIN {
                            return Err(self.bad(*mark, scope));
                        }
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
            let new = tail.node(0, What::Bytes(span));
            let behind = behind("drawing");
            let next = tail.elements(0).find(|k| is_among(behind, tail.tag(*k)));
            tail.put(0, new, next.unwrap_or(0));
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

    fn block<W: Write>(
        &mut self,
        zip: &mut zip::Writer<W>,
        at: &mut At<'_, '_>,
        block: &Block,
        laid: &Laid,
        scope: &Scope<'_, 'd>,
        blank: bool,
    ) -> Result<(), Error> {
        let mut to = laid.start;
        let mut from = block.first;
        for (kid, repeat) in block.kids.iter().zip(&laid.kids) {
            self.rows(zip, at, (from, kid.first - 1), to, scope, blank)?;
            to = repeat.start + repeat.total;
            from = kid.last + 1;
            let Some(mark) = kid.mark else { continue };
            let (_, list) = self.times(mark, scope)?;
            let around = at.list;
            if kid.each {
                at.list = Some((at.path.len(), kid.first));
            }
            for n in 0..repeat.count {
                let inner = list
                    .filter(|_| !repeat.blank)
                    .map(|l| scope.row(l, n as usize));
                let scope = inner.as_ref().unwrap_or(scope);
                at.path.push((kid.id, n));
                let copy = repeat.copy(kid, n);
                self.block(zip, at, kid, &copy, scope, blank || repeat.blank)?;
                at.path.pop();
            }
            at.list = around;
        }
        self.rows(zip, at, (from, block.last), to, scope, blank)
    }

    fn rows<W: Write>(
        &mut self,
        zip: &mut zip::Writer<W>,
        at: &mut At<'_, '_>,
        (from, last): (u32, u32),
        to: u32,
        scope: &Scope<'_, 'd>,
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
                        if let Some(formula) = sheet.formulas.get(*n as usize) {
                            text.clear();
                            at.moved
                                .formula(&formula.bits, &at.here(formula), false, &mut text);
                            if text.len() > FORMULA && !fits(&text) {
                                return Err(Error::BadValue {
                                    row: number.into(),
                                    column: formula.column,
                                    wrong: Wrong::Long,
                                });
                            }
                            at.out.extend_from_slice(text.as_bytes());
                        }
                    }
                    Piece::Array(n) => {
                        if let Some(formula) = sheet.formulas.get(*n as usize)
                            && let Some(area) = &formula.array
                        {
                            let area = at.moved.place(area, &at.here(formula), false);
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
                if at.out.len() > FULL {
                    self.wrote(at.out.len())?;
                    zip.write(&at.out)?;
                    at.out.clear();
                }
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
                let bad = |wrong| Error::BadValue {
                    row: row.into(),
                    column: fill.column,
                    wrong,
                };
                let (formula, value) = if let Value::Formula(formula, value) = value {
                    (Some(kept(formula).map_err(bad)?), *value)
                } else {
                    (None, value)
                };
                // The template says how a cell looks, and there is no part for more than a value and its formula.
                if matches!(
                    value,
                    Value::Formula(..)
                        | Value::Link(..)
                        | Value::Styled(..)
                        | Value::Noted(..)
                        | Value::Over(..)
                ) {
                    return Err(self.bad(*mark, scope));
                }
                let mut said = Vec::new();
                if let Some(formula) = &formula {
                    said.extend_from_slice(format!("<{prefix}f>").as_bytes());
                    characters(formula, &mut said);
                    said.extend_from_slice(format!("</{prefix}f>").as_bytes());
                }
                let mut cell = Vec::new();
                match typed(value, at.moved.book.from_1904, &mut cell) {
                    Some(Typed::Nothing) => {
                        if formula.is_some() {
                            at.out.push(b'>');
                            at.out.extend_from_slice(&said);
                            at.out.extend_from_slice(format!("</{prefix}c>").as_bytes());
                        } else {
                            at.out.extend_from_slice(b"/>");
                        }
                        return Ok(());
                    }
                    Some(Typed::Bad(wrong)) => return Err(bad(wrong)),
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
                            b">",
                            said.as_slice(),
                            b"<",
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
                        if formula.is_some() {
                            if text.len() > TEXT && text.encode_utf16().count() > TEXT {
                                return Err(bad(Wrong::Long));
                            }
                            let mut inside = Vec::new();
                            characters(&text, &mut inside);
                            at.out.extend_from_slice(b" t=\"str\">");
                            at.out.extend_from_slice(&said);
                            at.out.extend_from_slice(format!("<{prefix}v>").as_bytes());
                            at.out.extend_from_slice(&inside);
                            at.out
                                .extend_from_slice(format!("</{prefix}v></{prefix}c>").as_bytes());
                            return Ok(());
                        }
                        return self.texts(at, fill, row, vec![(0, text)]);
                    }
                }
            }
        }
        let mut texts = Vec::new();
        self.held = 0;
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
            // Three bytes at least for each letter that counts: what is behind that is too long whatever comes.
            if self.held > TEXT * 3 {
                break;
            }
            match item {
                Item::Text(run, text) => {
                    self.held += text.len();
                    out.push((*run, text.clone()));
                }
                Item::Mark(run, mark) => {
                    let text = self.words(*mark, scope)?;
                    self.held += text.len();
                    out.push((*run, text));
                }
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
                Err(self.bad(mark, scope))
            }
        }
    }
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
