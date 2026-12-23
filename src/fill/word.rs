use std::collections::{HashMap, HashSet};

use super::Render;
use super::data::{Data, Found, Scope};
use super::mark::{Act, MILLIMETRE};
use super::marks::{Fault, Marks, Part as Where, Place};
use crate::error::Error;
use crate::picture::Size;
use crate::tree::{Span, Tree, What};
use crate::xml::{digits, escape};

/// One step of writing a part. Everything between is copied as it stands.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Step {
    Bytes(Span),
    /// A text, between what opens and closes its run.
    Text(u32, Span, Span),
    /// A picture, no larger than the room there is.
    Picture(u32, Span, Span, u32),
    /// Up to the step behind it, as often as its mark says.
    Section(u32, u32),
    /// Only the first time a section is repeated.
    Once(Span),
    /// A number no other drawing of the file has.
    Number,
    /// What holds paragraphs ends here and must have one.
    Paragraph,
}

/// A part of a document, ready to be filled in.
#[derive(Clone, Debug)]
pub(crate) struct Page {
    bytes: Vec<u8>,
    steps: Vec<Step>,
    /// What is before the names of this part's elements: `w:`.
    prefix: String,
}

/// What opens a run and what closes it, around a mark.
#[derive(Clone, Copy)]
struct Slot {
    mark: u32,
    open: Span,
    close: Span,
}

enum Bit {
    Text(String),
    Mark(u32),
}

struct Builder<'m> {
    tree: Tree,
    prefix: Vec<u8>,
    slots: Vec<Slot>,
    marks: &'m mut Marks,
    part: Where,
    places: Vec<(u32, Place)>,
    /// Counted as people would: paragraphs outside tables, tables, rows, cells.
    paragraphs: u32,
    tables: u32,
    steps: Vec<Step>,
    /// How many steps there were when the last section ended.
    sealed: usize,
    page: u32,
    /// What was looked at for content controls already.
    free: HashSet<u32>,
}

const TWIP: f64 = 635.0;
/// A4 between margins of an inch.
const PAGE: u32 = (159.2 * MILLIMETRE) as u32;

/// Finds the marks of a part and puts together how it is written. `page` is how wide the text is.
pub(crate) fn compile(
    bytes: Vec<u8>,
    part: Where,
    marks: &mut Marks,
    page: &mut Option<u32>,
) -> Result<Page, Bad> {
    let tree = Tree::parse(bytes).ok_or(Bad::Broken)?;
    if fetches(&tree) {
        return Err(Bad::Linked);
    }
    let root = tree.root();
    let name = tree.tag(root).name();
    let prefix = name
        .get(..name.len() - tree.local(root).len())
        .unwrap_or_default()
        .to_vec();
    let first = marks.all.len();
    let mut b = Builder {
        prefix,
        slots: Vec::new(),
        marks,
        part,
        places: Vec::new(),
        paragraphs: 0,
        tables: 0,
        steps: Vec::new(),
        sealed: 0,
        page: 0,
        free: HashSet::new(),
        tree,
    };
    b.page = *page.get_or_insert_with(|| b.width_of_page().unwrap_or(PAGE));
    b.look(root, None);
    for (paragraph, place) in std::mem::take(&mut b.places) {
        b.split(paragraph, &place).ok_or(Bad::Broken)?;
    }
    for (open, close) in b.marks.pair(first) {
        if !b.wrap(open, close) {
            b.marks.wrong(Fault::Crossed, open);
        }
    }
    b.lower(0, false, b.page);
    let prefix = String::from_utf8(b.prefix).map_err(|_| Bad::Broken)?;
    Ok(Page {
        bytes: b.tree.bytes,
        steps: b.steps,
        prefix,
    })
}

/// Why a part cannot be a template.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Bad {
    Broken,
    Linked,
}

/// Whether a field brings in something from outside the file, or starts a program.
fn fetches(tree: &Tree) -> bool {
    let outside = |instruction: &str| {
        let word = instruction.split_whitespace().next().unwrap_or_default();
        [
            "DDE",
            "DDEAUTO",
            "INCLUDETEXT",
            "INCLUDEPICTURE",
            "INCLUDE",
            "IMPORT",
            "LINK",
        ]
        .iter()
        .any(|w| word.eq_ignore_ascii_case(w))
    };
    let mut open: Vec<String> = Vec::new();
    for id in tree.all(0) {
        match tree.local(id) {
            b"fldSimple" if tree.tag(id).text(b"instr").is_some_and(|i| outside(&i)) => {
                return true;
            }
            b"fldChar" => match tree.tag(id).get(b"fldCharType") {
                Some(b"begin") => open.push(String::new()),
                Some(b"end") if open.pop().is_some_and(|i| outside(&i)) => return true,
                _ => {}
            },
            b"instrText" => {
                if let (Some(last), Some(text)) = (open.last_mut(), tree.text(id)) {
                    last.push_str(&text);
                }
            }
            _ => {}
        }
    }
    open.iter().any(|i| outside(i))
}

impl Page {
    pub fn size(&self) -> usize {
        self.bytes.len() + self.steps.len() * size_of::<Step>()
    }
}

impl Builder<'_> {
    fn is(&self, id: u32, local: &[u8]) -> bool {
        self.tree
            .tag(id)
            .name()
            .strip_prefix(self.prefix.as_slice())
            == Some(local)
    }

    /// Whether an element is one of these.
    fn among(&self, id: u32, locals: &[&[u8]]) -> bool {
        let name = self.tree.tag(id).name();
        name.strip_prefix(self.prefix.as_slice())
            .is_some_and(|n| locals.contains(&n))
    }

    fn width_of_page(&self) -> Option<u32> {
        let body = self.tree.child(self.tree.root(), b"body")?;
        let section = self.tree.child(body, b"sectPr")?;
        let number = |element: &[u8], name: &[u8]| {
            let id = self.tree.child(section, element)?;
            digits(self.tree.tag(id).get(name)?)
        };
        let margins = number(b"pgMar", b"left")? + number(b"pgMar", b"right")?;
        let twips = number(b"pgSz", b"w")?.checked_sub(margins)?;
        (twips > 0).then_some((f64::from(twips) * TWIP) as u32)
    }

    /// Notes where each paragraph stands, and what should not be in a template.
    fn look(&mut self, id: u32, place: Option<Place>) {
        let mut place = place;
        let part = self.part;
        if self.is(id, b"p") {
            if place.is_none() {
                self.paragraphs += 1;
            }
            let number = self.paragraphs;
            let here = place.unwrap_or(Place::Paragraph { part, number });
            self.places.push((id, here.clone()));
            place = Some(here);
        } else if self.is(id, b"tbl") && place.is_none() {
            self.tables += 1;
            for (row, kid) in (1..).zip(self.rows(id, b"tr")) {
                for (column, cell) in (1..).zip(self.rows(kid, b"tc")) {
                    let table = self.tables;
                    self.look(
                        cell,
                        Some(Place::Table {
                            part,
                            table,
                            row,
                            column,
                        }),
                    );
                }
            }
            return;
        } else if self.among(
            id,
            &[
                b"ins",
                b"del",
                b"moveFrom",
                b"moveTo",
                b"cellIns",
                b"cellDel",
                b"cellMerge",
            ],
        ) || self.tree.local(id).ends_with(b"PrChange")
            || self.is(id, b"tblGridChange")
        {
            self.marks
                .problem(Fault::Revision, "", self.nearest(place.as_ref()));
        } else if self.is(id, b"commentReference") {
            self.marks
                .problem(Fault::Comment, "", self.nearest(place.as_ref()));
        }
        let mut kid = self.tree.kids(id).next().unwrap_or(0);
        while kid != 0 {
            self.look(kid, place.clone());
            kid = self.tree.next(kid);
        }
    }

    fn nearest(&self, place: Option<&Place>) -> Place {
        place.cloned().unwrap_or(Place::Paragraph {
            part: self.part,
            number: self.paragraphs,
        })
    }

    /// The rows of a table or the cells of a row, also those inside content controls. Everything else is looked through for changes.
    fn rows(&mut self, id: u32, what: &[u8]) -> Vec<u32> {
        let mut all = Vec::new();
        for kid in self.tree.kids(id).collect::<Vec<_>>() {
            if self.is(kid, what) {
                all.push(kid);
            } else if self.among(kid, &[b"sdt", b"sdtContent", b"customXml"]) {
                all.extend(self.rows(kid, what));
            } else {
                let table = self.tables;
                let part = self.part;
                self.look(
                    kid,
                    Some(Place::Table {
                        part,
                        table,
                        row: 1,
                        column: 1,
                    }),
                );
            }
        }
        all
    }

    /// The texts of a paragraph in order, with None where something else stands between them.
    fn texts(&self, id: u32, out: &mut Vec<(Option<u32>, String)>) -> Option<()> {
        let run = self.is(id, b"r");
        for kid in self.tree.elements(id) {
            if run && self.is(kid, b"t") {
                out.push((Some(kid), self.tree.text(kid)?));
            } else if self.is(kid, b"r") || self.among(kid, &INLINE) {
                self.texts(kid, out)?;
            } else if !self.among(kid, &UNSEEN) {
                out.push((None, "\n".to_owned()));
            }
        }
        Some(())
    }

    /// Puts each mark of a paragraph into a run of its own: Word tears them apart whenever somebody corrects a letter.
    fn split(&mut self, paragraph: u32, place: &Place) -> Option<()> {
        let mut texts = Vec::new();
        self.texts(paragraph, &mut texts)?;
        let all: String = texts.iter().map(|(_, t)| t.as_str()).collect();
        if !all.contains("{{") {
            return Some(());
        }
        let marks = self.marks.take(&all, &|| place.clone());
        let mut changed: HashMap<u32, Vec<Bit>> = HashMap::new();
        let mut runs: Vec<u32> = Vec::new();
        let mut from = 0;
        // Marks and texts are both in order: those that ended before this text are done with.
        let mut done = 0;
        for (id, text) in &texts {
            let to = from + text.len();
            let mut bits = Vec::new();
            let mut at = from;
            while marks.get(done).is_some_and(|(mark, _)| mark.end <= from) {
                done += 1;
            }
            for (mark, number) in marks.iter().skip(done).take_while(|(m, _)| m.start < to) {
                if mark.start > at {
                    bits.push(Bit::Text(all.get(at..mark.start)?.to_owned()));
                }
                if mark.start >= from {
                    bits.push(Bit::Mark(*number));
                }
                at = mark.end.min(to);
            }
            // Nothing of it is in a mark.
            let touched = at > from;
            if touched && at < to {
                bits.push(Bit::Text(all.get(at..to)?.to_owned()));
            }
            if touched && let Some(id) = id {
                let run = self.tree.up(*id);
                if runs.last() != Some(&run) {
                    runs.push(run);
                }
                changed.insert(*id, bits);
            }
            from = to;
        }
        for run in runs {
            self.rebuild(run, &mut changed);
        }
        Some(())
    }

    fn rebuild(&mut self, run: u32, changed: &mut HashMap<u32, Vec<Bit>>) {
        let What::Element(open, close) = self.tree.what(run) else {
            return;
        };
        let props = self.tree.elements(run).find(|k| self.is(*k, b"rPr"));
        let mut head = open.of(&self.tree.bytes).to_vec();
        if let Some(props) = props {
            head.extend_from_slice(self.tree.span(props).of(&self.tree.bytes));
        }
        let head = self.tree.add(&head);
        let mut runs = Vec::new();
        let mut held = Vec::new();
        for kid in self.tree.kids(run).collect::<Vec<_>>() {
            if Some(kid) == props {
                continue;
            }
            let Some(bits) = changed.remove(&kid) else {
                held.push(kid);
                continue;
            };
            for bit in bits {
                match bit {
                    Bit::Text(text) => {
                        let mut bytes = Vec::new();
                        write_text(&text, &self.prefix, &mut bytes);
                        let span = self.tree.add(&bytes);
                        held.push(self.tree.node(run, What::Bytes(span)));
                    }
                    Bit::Mark(mark) => {
                        if !held.is_empty() {
                            runs.push(self.run(head, close, &std::mem::take(&mut held)));
                        }
                        let id = self.tree.node(0, What::Slot(self.slots.len() as u32));
                        self.slots.push(Slot {
                            mark,
                            open: head,
                            close,
                        });
                        self.marks.set_node(mark, id);
                        runs.push(id);
                    }
                }
            }
        }
        if !held.is_empty() {
            runs.push(self.run(head, close, &held));
        }
        self.tree.replace(run, &runs);
        self.unbind(self.tree.up(run));
    }

    fn run(&mut self, open: Span, close: Span, inside: &[u32]) -> u32 {
        let run = self.tree.node(0, What::Element(open, close));
        self.tree.set_kids(run, inside);
        run
    }

    /// Takes a content control off the data it shows: Word would put that in place of what is filled in.
    fn unbind(&mut self, from: u32) {
        let mut at = from;
        while at != 0 && self.free.insert(at) {
            if self.is(at, b"sdt")
                && let Some(props) = self.tree.child(at, b"sdtPr")
            {
                let bound: Vec<u32> = self
                    .tree
                    .elements(props)
                    .filter(|k| matches!(self.tree.local(*k), b"dataBinding" | b"showingPlcHdr"))
                    .collect();
                for id in bound {
                    self.tree.remove(id);
                }
            }
            at = self.tree.up(at);
        }
    }

    fn above(&self, id: u32) -> Vec<u32> {
        let mut all = vec![id];
        let mut at = id;
        while at != 0 {
            at = self.tree.up(at);
            all.push(at);
        }
        all.reverse();
        all
    }

    fn paragraph_of(&self, id: u32) -> u32 {
        let mut at = id;
        while at != 0 && !self.is(at, b"p") {
            at = self.tree.up(at);
        }
        at
    }

    /// Whether there is anything to see in an element.
    fn shows(&self, id: u32) -> bool {
        self.tree.kids(id).any(|kid| match self.tree.what(kid) {
            What::Slot(_) | What::Section(_) => true,
            What::Element(..) if self.is(kid, b"r") => {
                self.tree.kids(kid).any(|k| !self.is(k, b"rPr"))
            }
            What::Element(..) => self.is(kid, b"sectPr") || self.shows(kid),
            What::Text(_) | What::Bytes(_) | What::Gone => false,
        })
    }

    /// Whether something stands on this side of a node, below another.
    fn beside(&self, id: u32, top: u32, before: bool) -> bool {
        let mut at = id;
        while at != top && at != 0 {
            let seen = self.tree.beside(at, before).any(|k| {
                matches!(self.tree.what(k), What::Slot(_) | What::Section(_))
                    || self.is(k, b"r")
                    || self.shows(k)
            });
            if seen {
                return true;
            }
            at = self.tree.up(at);
        }
        false
    }

    /// Makes a section of what is between two marks; false where nothing whole is.
    fn wrap(&mut self, open: u32, close: u32) -> bool {
        let (Some(first), Some(last)) = (self.marks.node(open), self.marks.node(close)) else {
            return false;
        };
        let (a, b) = (self.above(first), self.above(last));
        let shared = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
        let (Some(&at), Some(&from), Some(&to)) =
            (a.get(shared.wrapping_sub(1)), a.get(shared), b.get(shared))
        else {
            return false;
        };
        let (mut at, mut from, mut to) = (at, from, to);
        let paragraphs = (self.paragraph_of(first), self.paragraph_of(last));
        let inline = paragraphs.0 == paragraphs.1;
        if inline {
            if self.beside(first, from, true) || self.beside(last, to, false) {
                return false;
            }
        } else {
            // Marks in cells of one row mean the row.
            let mut row = at;
            while self.among(row, &[b"sdt", b"sdtContent", b"customXml"])
                || matches!(self.tree.what(row), What::Section(_))
            {
                row = self.tree.up(row);
            }
            if self.is(row, b"tr") {
                (from, to) = (row, row);
                at = self.tree.up(row);
            }
        }
        // Sections come here in the order they end: one that is there already is either between the two marks, and goes inside as a
        // whole, or was over before the first of them, and then nothing whole is left for this one.
        while let What::Section(other) = self.tree.what(at) {
            if other < open {
                return false;
            }
            (from, to) = (at, at);
            at = self.tree.up(at);
        }
        if !inline && !self.among(at, &BLOCKS) {
            return false;
        }
        let Some(section) = self.tree.around(from, to, What::Section(open)) else {
            return false;
        };
        self.tree.remove(first);
        self.tree.remove(last);
        if !inline {
            self.prune(section, paragraphs.0);
            self.prune(section, paragraphs.1);
            if from != to {
                for row in [from, to] {
                    if self.is(row, b"tr") && !self.shows(row) {
                        self.tree.remove(row);
                    }
                }
            }
        }
        true
    }

    /// Takes a paragraph away that held only a mark, and leaves the bookmarks that began or ended in it.
    fn prune(&mut self, section: u32, paragraph: u32) {
        if self.tree.up(paragraph) != section || self.shows(paragraph) {
            return;
        }
        let props = self.tree.child(paragraph, b"pPr");
        if props.is_some_and(|p| self.tree.child(p, b"sectPr").is_some()) {
            return;
        }
        let kept: Vec<u32> = self
            .tree
            .elements(paragraph)
            .filter(|k| self.among(*k, &BOOKMARKS))
            .collect();
        self.tree.replace(paragraph, &kept);
    }

    /// How wide a picture in a cell may be, if the cell says how wide it is.
    fn room(&self, cell: u32) -> Option<u32> {
        let props = self.tree.child(cell, b"tcPr")?;
        let width = self.tree.tag(self.tree.child(props, b"tcW")?);
        if width.get(b"type").is_some_and(|t| t != b"dxa") {
            return None;
        }
        let width = width.number(b"w").filter(|w| *w > 300)?;
        // Between the usual margins of a cell.
        Some(((f64::from(width) - 216.0) * TWIP) as u32)
    }

    fn put(&mut self, span: Span) {
        if span.is_empty() {
            return;
        }
        // What is behind a section is no part of it.
        if self.steps.len() != self.sealed
            && let Some(Step::Bytes(last)) = self.steps.last_mut()
            && last.to == span.from
        {
            last.to = span.to;
            return;
        }
        self.steps.push(Step::Bytes(span));
    }

    /// Puts together how it is written; `room` is how wide a picture may be there.
    fn lower(&mut self, id: u32, repeated: bool, room: u32) {
        match self.tree.what(id) {
            What::Gone => {}
            What::Text(span) => self.put(span),
            What::Bytes(span) => {
                self.put(span);
                self.lower_kids(id, repeated, room);
            }
            What::Slot(n) => {
                let Some(Slot { mark, open, close }) = self.slots.get(n as usize).copied() else {
                    return;
                };
                let step = match self.marks.act(mark) {
                    Some(Act::Picture(_)) => Step::Picture(mark, open, close, room),
                    Some(Act::Text) => Step::Text(mark, open, close),
                    _ => return,
                };
                self.steps.push(step);
            }
            What::Section(mark) => {
                let at = self.steps.len();
                self.steps.push(Step::Section(mark, 0));
                let each = self.marks.act(mark) == Some(Act::Each);
                self.lower_kids(id, repeated || each, room);
                self.sealed = self.steps.len();
                let end = self.steps.len() as u32;
                if let Some(step) = self.steps.get_mut(at) {
                    *step = Step::Section(mark, end);
                }
            }
            What::Element(open, close) => {
                if repeated && self.among(id, &BOOKMARKS) {
                    self.steps.push(Step::Once(open));
                    return;
                }
                if self.tree.local(id) == b"docPr"
                    && let Some((before, after)) = self.around_id(open)
                {
                    self.put(before);
                    self.steps.push(Step::Number);
                    self.put(after);
                } else {
                    self.put(open);
                }
                let cell = self.is(id, b"tc").then(|| self.room(id)).flatten();
                self.lower_kids(id, repeated, cell.unwrap_or(room));
                if self.among(id, &NEEDY) {
                    let last = self.tree.kids_back(id).find(|k| {
                        matches!(self.tree.what(*k), What::Element(..) | What::Section(_))
                            && !self.among(*k, &BOOKMARKS)
                    });
                    if !last.is_some_and(|k| self.is(k, b"p")) {
                        self.steps.push(Step::Paragraph);
                    }
                }
                self.put(close);
            }
        }
    }

    fn lower_kids(&mut self, id: u32, repeated: bool, room: u32) {
        let mut kid = self.tree.kids(id).next().unwrap_or(0);
        while kid != 0 {
            self.lower(kid, repeated, room);
            kid = self.tree.next(kid);
        }
    }

    /// The bytes of a tag before and behind the number in its attribute `id`.
    fn around_id(&self, open: Span) -> Option<(Span, Span)> {
        let bytes = open.of(&self.tree.bytes);
        let at = memchr::memmem::find(bytes, b" id=")? + 5;
        let len = bytes
            .get(at..)?
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count();
        let from = open.range().start;
        (len > 0).then(|| {
            (
                Span::new(from, from + at),
                Span::new(from + at + len, open.range().end),
            )
        })
    }
}

/// What may stand around runs in a paragraph.
const INLINE: [&[u8]; 10] = [
    b"hyperlink",
    b"smartTag",
    b"sdt",
    b"sdtContent",
    b"customXml",
    b"ins",
    b"moveTo",
    b"fldSimple",
    b"dir",
    b"bdo",
];
/// What nobody sees between two runs.
const UNSEEN: [&[u8]; 16] = [
    b"rPr",
    b"pPr",
    b"sdtPr",
    b"sdtEndPr",
    b"customXmlPr",
    b"smartTagPr",
    b"proofErr",
    b"bookmarkStart",
    b"bookmarkEnd",
    b"permStart",
    b"permEnd",
    b"commentRangeStart",
    b"commentRangeEnd",
    b"lastRenderedPageBreak",
    b"softHyphen",
    b"del",
];
/// What holds paragraphs, tables or rows.
const BLOCKS: [&[u8]; 11] = [
    b"body",
    b"tc",
    b"tbl",
    b"txbxContent",
    b"sdtContent",
    b"hdr",
    b"ftr",
    b"footnote",
    b"endnote",
    b"customXml",
    b"docPartBody",
];
/// What must end with a paragraph.
const NEEDY: [&[u8]; 6] = [
    b"tc",
    b"txbxContent",
    b"hdr",
    b"ftr",
    b"footnote",
    b"endnote",
];
const BOOKMARKS: [&[u8]; 4] = [b"bookmarkStart", b"bookmarkEnd", b"permStart", b"permEnd"];

/// A text as runs hold it.
fn write_text(text: &str, prefix: &[u8], out: &mut Vec<u8>) {
    out.push(b'<');
    out.extend_from_slice(prefix);
    out.extend_from_slice(b"t xml:space=\"preserve\">");
    escape(text, out);
    out.extend_from_slice(b"</");
    out.extend_from_slice(prefix);
    out.extend_from_slice(b"t>");
}

fn empty(name: &str, prefix: &str, out: &mut Vec<u8>) {
    for bit in ["<", prefix, name, "/>"] {
        out.extend_from_slice(bit.as_bytes());
    }
}

impl<'d> Render<'d> {
    /// Writes a part into the archive; the pictures it needs are noted.
    pub(super) fn page<W: std::io::Write>(
        &mut self,
        zip: &mut crate::zip::Writer<W>,
        name: &str,
        page: &Page,
        scope: &Scope<'_, 'd>,
    ) -> Result<(), Error> {
        zip.begin(name)?;
        let mut out = std::mem::take(&mut self.out);
        out.clear();
        self.steps(zip, page, 0..page.steps.len(), scope, true, &mut out)?;
        self.wrote(out.len())?;
        zip.write(&out)?;
        self.out = out;
        zip.end()
    }

    fn steps<W: std::io::Write>(
        &mut self,
        zip: &mut crate::zip::Writer<W>,
        page: &Page,
        steps: std::ops::Range<usize>,
        scope: &Scope<'_, 'd>,
        first: bool,
        out: &mut Vec<u8>,
    ) -> Result<(), Error> {
        let mut at = steps.start;
        while at < steps.end {
            let Some(step) = page.steps.get(at) else {
                break;
            };
            at += 1;
            match *step {
                Step::Bytes(span) => out.extend_from_slice(span.of(&page.bytes)),
                Step::Once(span) if first => out.extend_from_slice(span.of(&page.bytes)),
                Step::Once(_) => {}
                Step::Number => {
                    self.drawings += 1;
                    out.extend_from_slice(self.drawings.to_string().as_bytes());
                }
                Step::Paragraph => {
                    if !ends_with_paragraph(out, &page.prefix) {
                        empty("p", &page.prefix, out);
                    }
                }
                Step::Text(mark, open, close) => {
                    let text = match self.find(mark, scope) {
                        Found::Nothing | Found::Data(Data::None) => continue,
                        Found::Data(Data::Text(s) | Data::Value(s, _)) => s,
                        Found::Data(Data::Picture(_) | Data::Record(_) | Data::List(_))
                        | Found::Value(_) => return Err(self.bad(mark, scope)),
                    };
                    if text.is_empty() {
                        continue;
                    }
                    out.extend_from_slice(open.of(&page.bytes));
                    for (n, line) in text.split('\n').enumerate() {
                        if n > 0 {
                            empty("br", &page.prefix, out);
                        }
                        let line = line.strip_suffix('\r').unwrap_or(line);
                        for (n, cell) in line.split('\t').enumerate() {
                            if n > 0 {
                                empty("tab", &page.prefix, out);
                            }
                            if !cell.is_empty() {
                                write_text(cell, page.prefix.as_bytes(), out);
                            }
                        }
                    }
                    out.extend_from_slice(close.of(&page.bytes));
                }
                Step::Picture(mark, open, close, room) => {
                    let room = Size {
                        width: Some(room),
                        height: None,
                    };
                    let Some((id, width, height)) = self.picture(mark, scope, room)? else {
                        continue;
                    };
                    self.drawings += 1;
                    let n = self.drawings;
                    out.extend_from_slice(open.of(&page.bytes));
                    let p = &page.prefix;
                    out.extend_from_slice(
                        format!(
                            "<{p}drawing><wp:inline xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\">\
                             <wp:extent cx=\"{width}\" cy=\"{height}\"/><wp:docPr id=\"{n}\" name=\"Picture {n}\"/>\
                             <a:graphic xmlns:a=\"{DRAWING}/main\"><a:graphicData uri=\"{DRAWING}/picture\"><pic:pic xmlns:pic=\"{DRAWING}/picture\">\
                             <pic:nvPicPr><pic:cNvPr id=\"{n}\" name=\"Picture {n}\"/><pic:cNvPicPr/></pic:nvPicPr>{}\
                             </pic:pic></a:graphicData></a:graphic></wp:inline></{p}drawing>",
                            super::blip("pic", &id, width, height)
                        )
                        .as_bytes(),
                    );
                    out.extend_from_slice(close.of(&page.bytes));
                }
                Step::Section(mark, end) => {
                    let end = end as usize;
                    let (times, list) = self.times(mark, scope)?;
                    for n in 0..times {
                        self.repeat()?;
                        let inner = list.map(|l| scope.row(l, n));
                        let scope = inner.as_ref().unwrap_or(scope);
                        self.steps(zip, page, at..end, scope, first && n == 0, out)?;
                    }
                    at = end;
                }
            }
            // Enough is left to see what the last paragraph is.
            if out.len() > super::FULL {
                let kept = out.len() - 1024;
                self.wrote(kept)?;
                zip.write(out.get(..kept).unwrap_or_default())?;
                out.drain(..kept);
            }
        }
        Ok(())
    }
}

pub(crate) const DRAWING: &str = "http://schemas.openxmlformats.org/drawingml/2006";

fn ends_with_paragraph(out: &[u8], prefix: &str) -> bool {
    let Some(at) = memchr::memrchr(b'<', out) else {
        return false;
    };
    let last = out.get(at + 1..).unwrap_or_default();
    let (name, closes) = last
        .strip_prefix(b"/")
        .map_or((last, false), |name| (name, true));
    let is = name
        .strip_prefix(prefix.as_bytes())
        .and_then(|n| n.strip_prefix(b"p"));
    is.is_some_and(|rest| {
        (closes && rest == b">")
            || (!closes && rest.ends_with(b"/>") && matches!(rest.first(), Some(b' ' | b'/')))
    })
}
