//! A workbook that somebody made, changed in some of its cells. All else stays as it stands in the file.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::io::{Cursor, Write};

use flate2::{Compress, Compression};

use crate::book::{self, Styles, Typed, typed};
use crate::error::{Error, Limit, Wrong};
use crate::formula::{self, Bit};
use crate::kind::{Kind, kind};
use crate::package::{self, Relation, TYPES, relations_of};
use crate::read::letters as column_of;
use crate::scan::Scan;
use crate::tree::{Piece, Span, Tree, Walk, What, tag};
use crate::write::behind::{self, Note};
use crate::write::{HEAD, OFFICE, PACKAGE, ROWS, Style, TEXT, Value, characters, letters};
use crate::xml::{self, digits};
use crate::zip::{self, Directory, Packed, Stream, key};

/// A row from 1 and a column from 0.
type Place = (u32, usize);

/// What is to become of a cell.
#[derive(Debug, Default)]
struct Change {
    /// What stands in it, as the file has it.
    value: Option<Written>,
    style: Option<Style>,
}

/// A value as a workbook keeps it.
#[derive(Debug)]
struct Written {
    /// The type of the cell: none for a number.
    kind: &'static str,
    /// Which of the four looks for days and times shows it.
    dated: Option<u32>,
    formula: Option<String>,
    /// XML already.
    inside: String,
}

#[derive(Debug)]
struct Sheet {
    name: String,
    part: String,
    relations: Vec<Relation>,
    /// Read once something in it is changed.
    bytes: Option<Vec<u8>>,
    /// Cells that others cover: first and last row and column.
    merged: Vec<(Place, Place)>,
    /// Rows with the names of a table, and the first and last of its columns.
    heads: Vec<(u32, usize, usize)>,
    changes: BTreeMap<Place, Change>,
    notes: Vec<Note>,
}

/// A workbook to be changed: `.xlsx`, `.xltx`, or either with macros, which stay.
///
/// Only the cells that are named change. Everything else, known here or not, is in the new file as it was in the old one: pictures, charts, rules, print set-up, macros.
#[derive(Debug)]
pub struct Edit {
    file: Vec<u8>,
    directory: Directory,
    unpacked: u64,
    main: String,
    relations: Vec<Relation>,
    sheets: Vec<Sheet>,
    from_1904: bool,
}

impl Edit {
    /// Opens a workbook of at most so many bytes once unpacked.
    pub fn open(file: Vec<u8>, unpacked: u64) -> Result<Self, Error> {
        let mut cursor = Cursor::new(file.as_slice());
        let found = kind(&mut cursor)?;
        if !matches!(found, Kind::Xlsx | Kind::Xlsm | Kind::Xltx | Kind::Xltm) {
            return Err(Error::WrongKind(found));
        }
        let directory = Directory::read(&mut cursor, crate::kind::PARTS)?;
        let mut scan = Scan::new(Stream::new(cursor, unpacked), 1 << 20);
        let main = package::main_part(&mut scan, &directory)?;
        let main = main.ok_or_else(|| Error::damaged(""))?;
        let relations = package::relations(&mut scan, &directory, &main)?;
        let entry = directory.find(&main).ok_or_else(|| Error::damaged(&main))?;
        let workbook = scan.stream.whole(entry, unpacked)?;
        let workbook = Tree::parse(workbook).ok_or_else(|| Error::damaged(&main))?;
        let (names, from_1904) = book::names(&workbook);
        let mut sheets = Vec::new();
        for (name, id) in names {
            let found = relations.iter().find(|r| r.id == id);
            let Some(found) = found.filter(|r| r.kind == "worksheet" && !r.outside) else {
                continue;
            };
            let related = package::relations(&mut scan, &directory, &found.target)?;
            let mut heads = Vec::new();
            for table in related.iter().filter(|r| r.kind == "table" && !r.outside) {
                let entry = directory.find(&table.target);
                let entry = entry.ok_or_else(|| Error::damaged(&table.target))?;
                let bytes = scan.stream.whole(entry, unpacked)?;
                let tree = Tree::parse(bytes).ok_or_else(|| Error::damaged(&table.target))?;
                let said = tree.tag(tree.root());
                let without = said.number(b"headerRowCount") == Some(0);
                if let Some(((row, from), (_, to))) = said.get(b"ref").and_then(area)
                    && !without
                {
                    heads.push((row, from, to));
                }
            }
            sheets.push(Sheet {
                name,
                part: found.target.clone(),
                relations: related,
                bytes: None,
                merged: Vec::new(),
                heads,
                changes: BTreeMap::new(),
                notes: Vec::new(),
            });
        }
        drop(scan);
        Ok(Self {
            file,
            directory,
            unpacked,
            main,
            relations,
            sheets,
            from_1904,
        })
    }

    /// The names of the sheets, in their order.
    pub fn sheets(&self) -> impl Iterator<Item = &str> {
        self.sheets.iter().map(|s| s.name.as_str())
    }

    fn whole(&self, part: &str) -> Result<Vec<u8>, Error> {
        let entry = self.directory.find(part);
        let entry = entry.ok_or_else(|| Error::damaged(part))?;
        Stream::new(Cursor::new(self.file.as_slice()), self.unpacked).whole(entry, self.unpacked)
    }

    fn at(&mut self, name: &str, row: u32, column: usize) -> Result<&mut Sheet, Error> {
        let small = name.to_lowercase();
        let n = self
            .sheets
            .iter()
            .position(|s| s.name.to_lowercase() == small)
            .ok_or(Error::NoSheet)?;
        if row == 0 || row > ROWS || column >= 16_384 {
            return Err(bad(row, column, Wrong::Columns));
        }
        let part = match self.sheets.get(n) {
            Some(sheet) if sheet.bytes.is_none() => sheet.part.clone(),
            _ => String::new(),
        };
        let bytes = if part.is_empty() {
            None
        } else {
            Some(self.whole(&part)?)
        };
        let sheet = self.sheets.get_mut(n).ok_or(Error::NoSheet)?;
        if let Some(bytes) = bytes {
            sheet.merged = merged(&bytes).ok_or_else(|| Error::damaged(&part))?;
            sheet.bytes = Some(bytes);
        }
        Ok(sheet)
    }

    /// Puts a value into a cell, by its row from 1 and its column from 0. The cell keeps its look; a day in a cell that shows no days gets the format for it. `Value::Empty` empties it.
    ///
    /// [`Value::Styled`] and [`Value::Noted`] do what [`Edit::mark`] does.
    pub fn set(
        &mut self,
        sheet: &str,
        row: u32,
        column: usize,
        value: Value<'_>,
    ) -> Result<(), Error> {
        let from_1904 = self.from_1904;
        let sheet = self.at(sheet, row, column)?;
        let place = (row, column);
        let wrong = |wrong| bad(row, column, wrong);
        let covered = |((top, left), (bottom, right)): &(Place, Place)| {
            (*top..=*bottom).contains(&row)
                && (*left..=*right).contains(&column)
                && (*top, *left) != place
        };
        if sheet.merged.iter().any(covered) {
            return Err(wrong(Wrong::Covered));
        }
        let head =
            |(r, from, to): &(u32, usize, usize)| *r == row && (*from..=*to).contains(&column);
        if sheet.heads.iter().any(head) {
            return Err(wrong(Wrong::Header));
        }
        let mut value = value;
        let (mut style, mut note, mut formula) = (None, None, None);
        loop {
            value = match value {
                Value::Styled(inner, s) => {
                    style = Some(s.clone());
                    *inner
                }
                Value::Noted(inner, n) => {
                    note = Some(n);
                    *inner
                }
                Value::Formula(f, inner) => {
                    formula = Some(f.strip_prefix('=').unwrap_or(f));
                    *inner
                }
                Value::Over(..) => return Err(wrong(Wrong::Covered)),
                Value::Picture(_) => return Err(wrong(Wrong::Picture)),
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
                | Value::Link(..) => break,
            };
        }
        let written = written(value, formula, from_1904).map_err(wrong)?;
        let change = sheet.changes.entry(place).or_default();
        change.value = Some(written);
        if style.is_some() {
            change.style = style;
        }
        if let Some(note) = note {
            sheet.note(place, note).map_err(wrong)?;
        }
        Ok(())
    }

    /// Lets a cell stand out, and puts a note beside it, without touching what is in it: to show people what is wrong in the file they sent. A note takes the place of the one that is there.
    pub fn mark(
        &mut self,
        sheet: &str,
        row: u32,
        column: usize,
        style: &Style,
        note: Option<&str>,
    ) -> Result<(), Error> {
        let sheet = self.at(sheet, row, column)?;
        if *style != Style::default() {
            let change = sheet.changes.entry((row, column)).or_default();
            change.style = Some(style.clone());
        }
        if let Some(note) = note {
            let wrong = |wrong| bad(row, column, wrong);
            sheet.note((row, column), note).map_err(wrong)?;
        }
        Ok(())
    }

    /// Writes the changed file.
    pub fn save<W: Write>(&self, out: W) -> Result<W, Error> {
        let mut new = New::default();
        let mut gone: Vec<String> = Vec::new();
        let mut types: Vec<String> = Vec::new();
        let of = |kind: &str| {
            let found = self.relations.iter().find(|r| r.kind == kind && !r.outside);
            found.map(|r| r.target.clone())
        };
        let changed = self.sheets.iter().any(|s| !s.changes.is_empty());
        // Names that no part has yet.
        let tag = self.tag();
        let styles_part = of("styles").filter(|p| self.directory.find(p).is_some());
        let mut styles = match &styles_part {
            Some(part) => {
                let bytes = self.whole(part)?;
                Tree::parse(bytes.clone()).ok_or_else(|| Error::damaged(part))?;
                Styles::new(bytes)
            }
            None => None,
        };
        // Programs that care for no looks write none.
        if styles.is_none() && changed {
            styles = Styles::new(self.plain_looks()?);
        }
        for (n, sheet) in self.sheets.iter().enumerate() {
            let Some(bytes) = &sheet.bytes else {
                continue;
            };
            let mut bytes = if sheet.changes.is_empty() {
                bytes.clone()
            } else {
                sheet.rewrite(bytes, styles.as_mut())?
            };
            if !sheet.notes.is_empty() {
                self.notes(
                    sheet,
                    &format!("{tag}-{n}"),
                    &mut bytes,
                    &mut new,
                    &mut types,
                )?;
            }
            new.put(&sheet.part, bytes);
        }
        let mut listed = self.whole(TYPES)?;
        let relations_part = relations_of(&self.main);
        let mut relations = self.whole(&relations_part)?;
        if let Some(styles) = styles.filter(Styles::changed) {
            let part = styles_part.unwrap_or_else(|| {
                // Some programs look for it by this name only.
                let usual = "xl/styles.xml".to_owned();
                let part = if self.directory.find(&usual).is_some() {
                    format!("xl/{tag}-styles.xml")
                } else {
                    usual
                };
                types.push(format!("<Override PartName=\"/{part}\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml\"/>"));
                let line = format!("<Relationship Id=\"{tag}s\" Type=\"{OFFICE}/styles\" Target=\"/{part}\"/>");
                relations = package::add(Some(&relations), &[line], String::new);
                part
            });
            new.put(&part, styles.tree.written());
        }
        if changed {
            // Formulas are reckoned anew when the file is opened, and the order they were reckoned in is found anew.
            let tree = Tree::parse(self.whole(&self.main)?);
            let mut tree = tree.ok_or_else(|| Error::damaged(&self.main))?;
            book::reckon(&mut tree);
            new.put(&self.main, tree.written());
            if let Some(chain) = of("calcChain") {
                let without = |bytes: Vec<u8>, name: &str, is: &dyn Fn(xml::Tag<'_>) -> bool| {
                    let mut tree = Tree::parse(bytes).ok_or_else(|| Error::damaged(name))?;
                    for id in tree.all(0) {
                        if is(tree.tag(id)) {
                            tree.remove(id);
                        }
                    }
                    Ok::<_, Error>(tree.written())
                };
                relations = without(relations, &relations_part, &|t| {
                    t.text(b"Type").is_some_and(|k| k.ends_with("/calcChain"))
                })?;
                listed = without(listed, TYPES, &|t| {
                    t.text(b"PartName").is_some_and(|p| key(&p) == key(&chain))
                })?;
                gone.push(key(&chain));
            }
        }
        new.put(&relations_part, relations);
        types.push(package::RELATIONS.to_owned());
        for end in ["vml", "rels"] {
            if package::knows(&listed, end) {
                types.retain(|t| !t.contains(&format!("Extension=\"{end}\"")));
            }
        }
        types.dedup();
        new.put(TYPES, package::add(Some(&listed), &types, String::new));
        let mut zip = zip::Writer::new(out, 6);
        let mut stream = Stream::new(Cursor::new(self.file.as_slice()), self.unpacked);
        let pack = |bytes: &[u8]| zip::pack(&mut Compress::new(Compression::new(3), false), bytes);
        for entry in &self.directory.entries {
            if entry.name.ends_with('/') || gone.contains(&key(&entry.name)) {
                continue;
            }
            if let Some((_, bytes)) = new.0.remove(&key(&entry.name)) {
                zip.packed(&entry.name, &pack(&bytes)?)?;
                continue;
            }
            let packed = Packed {
                stored: entry.stored,
                crc: entry.crc,
                size: u32::try_from(entry.size).map_err(|_| Error::TooLarge(Limit::Unpacked))?,
                bytes: stream.packed(entry)?,
            };
            zip.packed(&entry.name, &packed)?;
        }
        for (_, (name, bytes)) in new.0 {
            zip.packed(&name, &pack(&bytes)?)?;
        }
        zip.finish()
    }

    /// Looks for a workbook that has none: as many as its cells ask for, all the same.
    fn plain_looks(&self) -> Result<Vec<u8>, Error> {
        let mut most = 0;
        for sheet in &self.sheets {
            let bytes = self.whole(&sheet.part)?;
            for at in memchr::memmem::find_iter(&bytes, b" s=\"") {
                let rest = bytes.get(at + 4..).unwrap_or_default();
                let end = rest.iter().take(6).position(|b| *b == b'"').unwrap_or(0);
                most = most.max(rest.get(..end).and_then(digits).unwrap_or(0));
            }
        }
        let look = "<xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\"/>";
        let looks = look.repeat(most.min(64_000) as usize + 1);
        Ok(format!("{LOOKS}{looks}</cellXfs></styleSheet>").into_bytes())
    }

    fn tag(&self) -> String {
        (0..)
            .map(|n| format!("edited{n}"))
            .find(|tag| {
                let used = format!("/{tag}-");
                !self
                    .directory
                    .entries
                    .iter()
                    .any(|e| e.name.contains(&used))
            })
            .unwrap_or_default()
    }

    /// Puts notes into the parts a sheet has for them, or into new ones.
    fn notes(
        &self,
        sheet: &Sheet,
        tag: &str,
        bytes: &mut Vec<u8>,
        new: &mut New,
        types: &mut Vec<String>,
    ) -> Result<(), Error> {
        let of = |kind: &str| {
            let found = sheet
                .relations
                .iter()
                .find(|r| r.kind == kind && !r.outside);
            found.map(|r| r.target.clone())
        };
        let mut relations = Vec::new();
        let mut relate = |id: &str, kind: &str, part: &str| {
            relations.push(format!(
                "<Relationship Id=\"{id}\" Type=\"{OFFICE}/{kind}\" Target=\"/{part}\"/>"
            ));
        };
        let mut fresh = sheet.notes.clone();
        if let Some(part) = of("comments") {
            let tree = Tree::parse(self.whole(&part)?).ok_or_else(|| Error::damaged(&part))?;
            let (after, known) =
                with_notes(tree, &sheet.notes).ok_or_else(|| Error::damaged(&part))?;
            // Those that take the place of others have their box already.
            fresh.retain(|(row, column, _)| !known.contains(&(*row, *column)));
            new.put(&part, after);
        } else {
            let part = format!("xl/{tag}-comments.xml");
            new.put(&part, behind::comments(&sheet.notes));
            types.push(format!("<Override PartName=\"/{part}\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.comments+xml\"/>"));
            relate(&format!("{tag}c"), "comments", &part);
        }
        let legacy = legacy(bytes, &sheet.relations);
        if let Some(part) = legacy {
            let shapes = String::from_utf8_lossy(&self.whole(&part)?).into_owned();
            let most = shapes
                .split("_x0000_s")
                .skip(1)
                .filter_map(|s| {
                    let end = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
                    digits(s.get(..end)?.as_bytes())
                })
                .max()
                .unwrap_or(1024);
            let mut boxes = Vec::new();
            if !shapes.contains("id=\"_x0000_t202\"") {
                boxes.extend_from_slice(behind::BOX.as_bytes());
            }
            for (id, note) in (most + 1..).zip(&fresh) {
                behind::note_box(id, note, &mut boxes);
            }
            let end = shapes.rfind("</").ok_or_else(|| Error::damaged(&part))?;
            let (before, close) = shapes.split_at_checked(end).unwrap_or_default();
            let all = [before.as_bytes(), &boxes, close.as_bytes()].concat();
            new.put(&part, all);
        } else {
            let part = format!("xl/drawings/{tag}.vml");
            let (boxes, _) = behind::boxes(1, &sheet.notes);
            new.put(&part, boxes);
            types.push("<Default Extension=\"vml\" ContentType=\"application/vnd.openxmlformats-officedocument.vmlDrawing\"/>".to_owned());
            let id = format!("{tag}v");
            relate(&id, "vmlDrawing", &part);
            let (at, prefix) = place(bytes).ok_or_else(|| Error::damaged(&sheet.part))?;
            let line = format!("<{prefix}legacyDrawing xmlns:r=\"{OFFICE}\" r:id=\"{id}\"/>");
            bytes.splice(at..at, line.into_bytes());
        }
        if !relations.is_empty() {
            let name = relations_of(&sheet.part);
            let before = match self.directory.find(&name) {
                Some(_) => Some(self.whole(&name)?),
                None => None,
            };
            let empty = || {
                format!("{HEAD}<Relationships xmlns=\"{PACKAGE}/relationships\"></Relationships>")
            };
            let after = package::add(before.as_deref(), &relations, empty);
            new.put(&name, after);
        }
        Ok(())
    }
}

/// Parts that are written anew, by the names that tell them apart, with the names they get.
#[derive(Default)]
struct New(BTreeMap<String, (String, Vec<u8>)>);

impl New {
    fn put(&mut self, part: &str, bytes: Vec<u8>) {
        self.0.insert(key(part), (part.to_owned(), bytes));
    }
}

/// The least a workbook says of looks, for one that says nothing.
const LOOKS: &str = "<styleSheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><fonts count=\"1\"><font><sz val=\"11\"/><name val=\"Calibri\"/><family val=\"2\"/></font></fonts>\
<fills count=\"2\"><fill><patternFill patternType=\"none\"/></fill><fill><patternFill patternType=\"gray125\"/></fill></fills><borders count=\"1\"><border><left/><right/><top/><bottom/><diagonal/></border></borders>\
<cellStyleXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/></cellStyleXfs><cellXfs>";

/// What a sheet has behind the boxes of its notes (ISO/IEC 29500-1 18.3.1.99).
const BEHIND: [&[u8]; 8] = [
    b"legacyDrawingHF",
    b"drawingHF",
    b"picture",
    b"oleObjects",
    b"controls",
    b"webPublishItems",
    b"tableParts",
    b"extLst",
];

fn bad(row: u32, column: usize, wrong: Wrong) -> Error {
    Error::BadValue {
        row: row.into(),
        column,
        wrong,
    }
}

/// `A1:B2` as two places; a place alone is both.
fn area(text: &[u8]) -> Option<(Place, Place)> {
    let place = |text: &[u8]| {
        let (column, row) = column_of(text)?;
        Some((digits(row)?, column))
    };
    let colon = text.iter().position(|b| *b == b':');
    match colon {
        Some(at) => Some((place(text.get(..at)?)?, place(text.get(at + 1..)?)?)),
        None => place(text).map(|p| (p, p)),
    }
}

fn merged(bytes: &[u8]) -> Option<Vec<(Place, Place)>> {
    let mut all = Vec::new();
    for at in memchr::memmem::find_iter(bytes, b"mergeCell ") {
        let rest = bytes.get(at..)?;
        let end = xml::tag_end(rest, &mut 0, &mut 0)?;
        all.extend(xml::Tag(rest.get(..end)?).get(b"ref").and_then(area));
    }
    Some(all)
}

/// Where the boxes of the notes are to be named in a sheet, and what stands before the names of its elements. Only what is behind the rows is looked at.
fn place(bytes: &[u8]) -> Option<(usize, String)> {
    let mut walk = Walk {
        at: memchr::memmem::rfind(bytes, b"sheetData")?,
    };
    walk.at += memchr::memchr(b'>', bytes.get(walk.at..)?)? + 1;
    let mut deep = 0;
    loop {
        let from = walk.at;
        let Piece::Tag(span) = walk.next(bytes).filter(|p| *p != Piece::End)? else {
            continue;
        };
        let tag = tag(bytes, span);
        let known = BEHIND.contains(&tag.local());
        if deep == 0 && (tag.closes() || known) {
            let name = tag.name();
            let prefix = name.get(..name.len() - tag.local().len())?;
            return Some((from, String::from_utf8_lossy(prefix).into_owned()));
        }
        if tag.closes() {
            deep -= 1;
        } else if !tag.empty() {
            deep += 1;
        }
    }
}

/// The part with the boxes of the notes of a sheet: that of the element `legacyDrawing`, not that of its headers.
fn legacy(bytes: &[u8], relations: &[Relation]) -> Option<String> {
    let mut found = memchr::memmem::find_iter(bytes, b"legacyDrawing ");
    let rest = bytes.get(found.next()?..)?;
    let end = xml::tag_end(rest, &mut 0, &mut 0)?;
    let id = xml::Tag(rest.get(..end)?).text(b"id")?;
    let found = relations.iter().find(|r| r.id == id && !r.outside);
    found.map(|r| r.target.clone())
}

fn written(value: Value<'_>, formula: Option<&str>, from_1904: bool) -> Result<Written, Wrong> {
    let mut out = Vec::new();
    let sort = typed(&value, from_1904, &mut out);
    let mut written = Written {
        kind: "",
        dated: None,
        formula: None,
        inside: String::new(),
    };
    if let Some(formula) = formula {
        if formula.is_empty() || formula.encode_utf16().count() > 8192 {
            return Err(Wrong::Long);
        }
        let mut text = Vec::new();
        characters(formula, &mut text);
        written.formula = String::from_utf8(text).ok();
    }
    match sort {
        Some(Typed::Bad(wrong)) => return Err(wrong),
        Some(Typed::Nothing) => {}
        Some(Typed::Number) => {}
        Some(Typed::Bool) => written.kind = "b",
        Some(Typed::Dated(n)) => written.dated = Some(n),
        None => {
            let text = String::from_utf8(std::mem::take(&mut out)).unwrap_or_default();
            if text.encode_utf16().count() > TEXT {
                return Err(Wrong::Long);
            }
            if !text.is_empty() {
                written.kind = if formula.is_some() {
                    "str"
                } else {
                    "inlineStr"
                };
                characters(&text, &mut out);
            }
        }
    }
    written.inside = String::from_utf8(out).unwrap_or_default();
    Ok(written)
}

/// Puts notes among those that are there; gives the places that had one already.
fn with_notes(mut tree: Tree, notes: &[Note]) -> Option<(Vec<u8>, Vec<Place>)> {
    let root = tree.root();
    let list = tree.child(root, b"commentList")?;
    let name = tree.tag(root).name().to_vec();
    let prefix = String::from_utf8_lossy(name.strip_suffix(b"comments")?).into_owned();
    let mut known = Vec::new();
    for (row, column, text) in notes {
        let mut line = Vec::new();
        behind::note(*row, *column, text, &prefix, &mut line);
        let place = (*row, *column);
        let at = |tree: &Tree, id: u32| {
            let said = tree.tag(id).get(b"ref").and_then(area);
            said.map(|(place, _)| place)
        };
        let same = tree.elements(list).find(|k| at(&tree, *k) == Some(place));
        if let Some(old) = same {
            known.push(place);
            let span = tree.add(&line);
            let new = tree.node(list, What::Bytes(span), Vec::new());
            tree.replace(old, &[new]);
        } else {
            tree.insert(list, &line, &[]);
        }
    }
    Some((tree.written(), known))
}

impl Sheet {
    fn note(&mut self, (row, column): Place, text: &str) -> Result<(), Wrong> {
        if text.encode_utf16().count() > TEXT {
            return Err(Wrong::Long);
        }
        self.notes.retain(|(r, c, _)| (*r, *c) != (row, column));
        self.notes.push((row, column, text.to_owned()));
        self.notes.sort_by_key(|(row, column, _)| (*row, *column));
        Ok(())
    }

    /// Goes through the sheet once and writes it with its changes.
    fn rewrite(&self, bytes: &[u8], mut styles: Option<&mut Styles>) -> Result<Vec<u8>, Error> {
        let broken = || Error::damaged(&self.part);
        let mut out = Vec::with_capacity(bytes.len() + self.changes.len() * 80);
        let mut changes = self.changes.iter().peekable();
        let mut walk = Walk::default();
        let mut prefix = String::new();
        let mut rows = Rows {
            part: &self.part,
            lost: HashMap::new(),
        };
        let mut row = 0;
        let mut copied = 0;
        loop {
            let from = walk.at;
            let piece = walk.next(bytes).ok_or_else(broken)?;
            let Piece::Tag(span) = piece else {
                if piece == Piece::End {
                    break;
                }
                continue;
            };
            let tag = tag(bytes, span);
            match (tag.local(), tag.closes()) {
                (b"worksheet", false) => {
                    let name = String::from_utf8_lossy(tag.name());
                    name.trim_end_matches("worksheet").clone_into(&mut prefix);
                }
                (b"dimension", false) => {
                    // Programs that trust it would not see what stands beyond.
                    let said = tag.get(b"ref").and_then(area);
                    if let Some((first, last)) = said {
                        let grown = self.grown(first, last);
                        out.extend_from_slice(bytes.get(copied..from).unwrap_or_default());
                        out.extend_from_slice(
                            format!("<{prefix}dimension ref=\"{grown}\"").as_bytes(),
                        );
                        out.extend_from_slice(if tag.empty() { b"/>" } else { b">" });
                        copied = walk.at;
                    }
                }
                (b"sheetData", closes) if closes || tag.empty() => {
                    out.extend_from_slice(bytes.get(copied..from).unwrap_or_default());
                    if tag.empty() {
                        out.extend_from_slice(format!("<{prefix}sheetData>").as_bytes());
                    }
                    while let Some((number, _)) = changes.peek().map(|(p, _)| **p) {
                        rows.fresh(
                            number,
                            &mut changes,
                            &prefix,
                            styles.as_deref_mut(),
                            &mut out,
                        )?;
                    }
                    out.extend_from_slice(format!("</{prefix}sheetData>").as_bytes());
                    copied = walk.at;
                }
                (b"row", false) => {
                    let number = tag.number(b"r").unwrap_or(row + 1);
                    if number <= row {
                        return Err(broken());
                    }
                    row = number;
                    let next = changes.peek().map(|((r, _), _)| *r);
                    // A row without its number would be another once one is put before it.
                    let touched = next.is_some_and(|n| n <= row)
                        || tag.get(b"r").is_none()
                        || !rows.lost.is_empty();
                    if !touched {
                        continue;
                    }
                    out.extend_from_slice(bytes.get(copied..from).unwrap_or_default());
                    while let Some((before, _)) = changes.peek().map(|(p, _)| **p) {
                        if before >= row {
                            break;
                        }
                        rows.fresh(
                            before,
                            &mut changes,
                            &prefix,
                            styles.as_deref_mut(),
                            &mut out,
                        )?;
                    }
                    out.extend_from_slice(format!("<{prefix}row r=\"{row}\"").as_bytes());
                    for (name, value) in tag.attributes() {
                        // `spans` says how far the row went.
                        if !matches!(name, b"r" | b"spans") {
                            attribute(name, value, &mut out);
                        }
                    }
                    out.push(b'>');
                    let empty = tag.empty();
                    rows.old(
                        row,
                        (bytes, &mut walk, empty),
                        &mut changes,
                        &prefix,
                        styles.as_deref_mut(),
                        &mut out,
                    )?;
                    out.extend_from_slice(format!("</{prefix}row>").as_bytes());
                    copied = walk.at;
                }
                _ => {}
            }
        }
        out.extend_from_slice(bytes.get(copied..).unwrap_or_default());
        Ok(out)
    }

    fn grown(&self, first: Place, last: Place) -> String {
        let (mut first, mut last) = (first, last);
        for ((row, column), change) in &self.changes {
            if change.value.is_some() {
                first = (first.0.min(*row), first.1.min(*column));
                last = (last.0.max(*row), last.1.max(*column));
            }
        }
        format!(
            "{}{}:{}{}",
            letters(first.1),
            first.0,
            letters(last.1),
            last.0
        )
    }
}

fn attribute(name: &[u8], value: &[u8], out: &mut Vec<u8>) {
    out.push(b' ');
    out.extend_from_slice(name);
    out.extend_from_slice(b"=\"");
    crate::tree::quoted(value, out);
    out.push(b'"');
}

type Changes<'c> = std::iter::Peekable<std::collections::btree_map::Iter<'c, Place, Change>>;

/// Writes the rows that change.
struct Rows<'p> {
    part: &'p str,
    /// Formulas that others share and that are gone: those have to be written out.
    lost: HashMap<u32, (Place, Vec<Bit>)>,
}

impl Rows<'_> {
    /// A row that was not there.
    fn fresh(
        &mut self,
        row: u32,
        changes: &mut Changes<'_>,
        prefix: &str,
        mut styles: Option<&mut Styles>,
        out: &mut Vec<u8>,
    ) -> Result<(), Error> {
        out.extend_from_slice(format!("<{prefix}row r=\"{row}\">").as_bytes());
        while let Some((place, change)) = changes.next_if(|(p, _)| p.0 == row) {
            self.cell(*place, None, change, prefix, styles.as_deref_mut(), out)?;
        }
        out.extend_from_slice(format!("</{prefix}row>").as_bytes());
        Ok(())
    }

    /// A row that is there: the cells that do not change are copied.
    fn old(
        &mut self,
        row: u32,
        (bytes, walk, empty): (&[u8], &mut Walk, bool),
        changes: &mut Changes<'_>,
        prefix: &str,
        mut styles: Option<&mut Styles>,
        out: &mut Vec<u8>,
    ) -> Result<(), Error> {
        let broken = || Error::damaged(self.part);
        let mut next = 0;
        loop {
            if empty {
                break;
            }
            let from = walk.at;
            let piece = walk.next(bytes).ok_or_else(broken)?;
            let Piece::Tag(span) = piece else {
                if piece == Piece::End {
                    return Err(broken());
                }
                continue;
            };
            let first = tag(bytes, span);
            if first.closes() {
                break;
            }
            // Goes to the end of the element, whatever it is.
            let mut deep = i32::from(!first.empty());
            let mut formula: Option<(Span, Option<Span>)> = None;
            let mut inside = false;
            // Where the formula ends.
            let mut behind = from;
            while deep > 0 {
                match walk.next(bytes).ok_or_else(broken)? {
                    Piece::Tag(span) => {
                        let inner = tag(bytes, span);
                        inside = inner.local() == b"f" && !inner.closes() && !inner.empty();
                        if inner.local() == b"f" {
                            behind = walk.at;
                        }
                        if inner.closes() {
                            deep -= 1;
                        } else {
                            deep += i32::from(!inner.empty());
                            if inner.local() == b"f" {
                                formula = Some((span, None));
                            }
                        }
                    }
                    Piece::Text(span) => {
                        if let Some((_, text)) = formula.as_mut().filter(|_| inside) {
                            *text = Some(span);
                        }
                    }
                    Piece::End => return Err(broken()),
                    Piece::Raw(_) | Piece::Other(_) => {}
                }
            }
            if first.local() != b"c" {
                out.extend_from_slice(bytes.get(from..walk.at).unwrap_or_default());
                continue;
            }
            let column = first.get(b"r").and_then(column_of).map_or(next, |(c, _)| c);
            next = column + 1;
            while let Some((place, change)) = changes.next_if(|(p, _)| p.0 == row && p.1 < column) {
                self.cell(*place, None, change, prefix, styles.as_deref_mut(), out)?;
            }
            let place = (row, column);
            let change = changes.next_if(|(p, _)| **p == place).map(|(_, c)| c);
            let old = Old {
                first,
                whole: bytes.get(from..walk.at).unwrap_or_default(),
                behind: bytes.get(behind..walk.at).unwrap_or_default(),
                formula: formula.map(|(f, text)| {
                    let mut said = String::new();
                    let text = text.map(|t| t.of(bytes)).unwrap_or_default();
                    xml::unescape(text, &mut said);
                    (tag(bytes, f), said)
                }),
            };
            match change {
                Some(change) => self.cell(
                    place,
                    Some(&old),
                    change,
                    prefix,
                    styles.as_deref_mut(),
                    out,
                )?,
                None => self.copy(place, &old, prefix, out),
            }
        }
        while let Some((place, change)) = changes.next_if(|(p, _)| p.0 == row) {
            self.cell(*place, None, change, prefix, styles.as_deref_mut(), out)?;
        }
        Ok(())
    }

    /// The formula of a cell that shares it with one that is gone.
    fn own_formula(&self, (row, column): Place, old: &Old<'_>) -> Option<String> {
        let (said, text) = old.formula.as_ref()?;
        if said.get(b"t") != Some(b"shared") || !text.is_empty() {
            return None;
        }
        let ((from, first), bits) = self.lost.get(&said.number(b"si")?)?;
        let down = i64::from(row) - i64::from(*from);
        let bits = formula::shared(bits, down, column as i64 - *first as i64);
        let settled = formula::settle(bits, &|_| false);
        settled.into_iter().next().map(|bit| match bit {
            Bit::Text(text) => text,
            Bit::Area(area) => area.written(),
            Bit::Columns(whole) => whole.written(),
        })
    }

    /// A cell that does not change, in a row that does.
    fn copy(&self, place: Place, old: &Old<'_>, prefix: &str, out: &mut Vec<u8>) {
        let formula = self.own_formula(place, old);
        if formula.is_none() && old.first.get(b"r").is_some() {
            out.extend_from_slice(old.whole);
            return;
        }
        self.open(place, old.first, &[], prefix, out);
        // What was in the cell, without its first tag and a formula that is written anew.
        let first = old.first.0.len() + 2;
        let mut rest = old.whole.get(first..).unwrap_or_default();
        if let Some(formula) = formula {
            out.extend_from_slice(format!("<{prefix}f>{formula}</{prefix}f>").as_bytes());
            rest = old.behind;
        }
        if old.first.empty() {
            let shut = out.pop();
            debug_assert_eq!(shut, Some(b'>'));
            out.extend_from_slice(b"/>");
        }
        out.extend_from_slice(rest);
    }

    /// The first tag of a cell with other attributes than it had.
    fn open(
        &self,
        (row, column): Place,
        old: xml::Tag<'_>,
        other: &[(&str, String)],
        prefix: &str,
        out: &mut Vec<u8>,
    ) {
        out.extend_from_slice(format!("<{prefix}c r=\"{}{row}\"", letters(column)).as_bytes());
        for (name, value) in old.attributes() {
            if name != b"r" && !other.iter().any(|(n, _)| n.as_bytes() == name) {
                attribute(name, value, out);
            }
        }
        for (name, value) in other.iter().filter(|(_, v)| !v.is_empty()) {
            attribute(name.as_bytes(), value.as_bytes(), out);
        }
        out.push(b'>');
    }

    fn cell(
        &mut self,
        place: Place,
        old: Option<&Old<'_>>,
        change: &Change,
        prefix: &str,
        styles: Option<&mut Styles>,
        out: &mut Vec<u8>,
    ) -> Result<(), Error> {
        let (row, column) = place;
        let nothing = xml::Tag(b"c/");
        let first = old.map_or(nothing, |o| o.first);
        let mut style = first.number(b"s").unwrap_or(0);
        if let Some(styles) = styles {
            let dated = change.value.as_ref().and_then(|v| v.dated);
            style = styles.of_value(style, dated);
            if let Some(over) = &change.style {
                style = styles
                    .styled(style, over)
                    .ok_or_else(|| bad(row, column, Wrong::Styles))?;
            }
        }
        let look = if style > 0 {
            style.to_string()
        } else {
            String::new()
        };
        let Some(value) = &change.value else {
            // Only how it looks changes.
            let Some(old) = old else {
                self.open(place, nothing, &[("s", look)], prefix, out);
                out.pop();
                out.extend_from_slice(b"/>");
                return Ok(());
            };
            let mut head = Vec::new();
            self.open(place, first, &[("s", look)], prefix, &mut head);
            let mut whole = Vec::new();
            self.copy(place, old, prefix, &mut whole);
            let end = xml::tag_end(&whole, &mut 0, &mut 0).unwrap_or(0);
            if first.empty() {
                head.pop();
                head.extend_from_slice(b"/>");
            }
            out.extend_from_slice(&head);
            out.extend_from_slice(whole.get(end + 1..).unwrap_or_default());
            return Ok(());
        };
        if let Some((said, text)) = old.and_then(|o| o.formula.as_ref()) {
            let several = said.get(b"ref").and_then(area).is_some_and(|(a, b)| a != b);
            match said.get(b"t") {
                Some(b"shared") if !text.is_empty() => {
                    if let Some(n) = said.number(b"si") {
                        let bits = formula::parse(text, &|_| Some(0));
                        self.lost.insert(n, (place, bits));
                    }
                }
                Some(b"array" | b"dataTable") if several => {
                    return Err(bad(row, column, Wrong::Array));
                }
                _ => {}
            }
        }
        // `cm` and `vm` say something of the value that is gone.
        let gone = |n| (n, String::new());
        let kind = ("t", value.kind.to_owned());
        self.open(
            place,
            first,
            &[("s", look), kind, gone("cm"), gone("vm")],
            prefix,
            out,
        );
        let mut inside = String::new();
        if let Some(formula) = &value.formula {
            let _ = write!(inside, "<{prefix}f>{formula}</{prefix}f>");
        }
        if value.kind == "inlineStr" {
            let _ = write!(
                inside,
                "<{prefix}is><{prefix}t xml:space=\"preserve\">{}</{prefix}t></{prefix}is>",
                value.inside
            );
        } else if !value.inside.is_empty() {
            let _ = write!(inside, "<{prefix}v>{}</{prefix}v>", value.inside);
        }
        if inside.is_empty() {
            out.pop();
            out.extend_from_slice(b"/>");
        } else {
            out.extend_from_slice(inside.as_bytes());
            out.extend_from_slice(format!("</{prefix}c>").as_bytes());
        }
        Ok(())
    }
}

/// A cell as it stands in the file.
struct Old<'b> {
    first: xml::Tag<'b>,
    whole: &'b [u8],
    /// What is behind its formula.
    behind: &'b [u8],
    /// The tag of its formula and the formula.
    formula: Option<(xml::Tag<'b>, String)>,
}
