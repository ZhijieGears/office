//! A workbook that somebody made, changed in some of its cells. All else stays as it stands in the file.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;
use std::io::{Cursor, Write};

use flate2::{Compress, Compression};

use crate::areas::{Areas, Place};
use crate::book::{self, Styles, Typed, typed};
use crate::error::{Error, Limit, Wrong};
use crate::formula::{self, Bit};
use crate::kind::{self, Kind};
use crate::package::{self, Relations, TYPES, relations_of};
use crate::read::{column as column_of, letters as begin};
use crate::scan::Scan;
use crate::tree::{Piece, Span, Tree, Walk, one_way, tag};
use crate::write::behind::{self, Note, behind, is_among};
use crate::write::{
    HEAD, LINKS, OFFICE, PACKAGE, ROWS, Style, TEXT, Value, characters, formats, kept, leads,
    letters,
};
use crate::xml::{self, Guide, Whose, digits};
use crate::zip::{self, Directory, Packed, Stream, key};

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
    relations: Relations,
    /// Rows with the names of a table, each with the first and last of its columns.
    heads: Vec<(Place, Place)>,
    /// Read once something in it is changed.
    found: Option<Found>,
    changes: BTreeMap<Place, Change>,
    notes: BTreeMap<Place, String>,
    /// Where cells lead that did not before.
    links: BTreeMap<Place, String>,
}

/// What has to be known of a sheet before anything in it is changed.
#[derive(Debug, Default)]
struct Found {
    bytes: Vec<u8>,
    /// Cells that others cover.
    covered: Areas,
    /// The names of tables.
    heads: Areas,
    /// Cells that have one formula together.
    arrays: Areas,
    /// Columns with a look: the last of them by the first, and the look.
    columns: BTreeMap<usize, (usize, u32)>,
    links: usize,
    /// What stands before the names of its elements.
    prefix: String,
    /// The tag its rows stand in, and the one that closes it: empty where the first does both.
    data: (Span, Span),
    /// Its rows: their numbers, where they begin, and whether they say their number themselves.
    rows: Vec<(u32, usize, bool)>,
    /// What the prefixes stand for where its rows begin.
    guide: Guide,
    dimension: Option<Span>,
    /// How many bytes are behind its rows.
    behind: usize,
    /// The part with the boxes of its notes, by the number of its relation.
    boxes: Option<String>,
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
    relations: Relations,
    sheets: Vec<Sheet>,
    /// The places of the sheets by their names in small letters.
    places: HashMap<String, usize>,
    from_1904: bool,
}

impl Edit {
    /// Opens a workbook of at most so many bytes once unpacked.
    pub fn open(file: Vec<u8>, unpacked: u64) -> Result<Self, Error> {
        let mut cursor = Cursor::new(file.as_slice());
        let found = kind::of(&mut cursor)?;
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
        let workbook = Tree::own(workbook).ok_or_else(|| Error::damaged(&main))?;
        let (names, from_1904) = book::names(&workbook).ok_or_else(|| Error::damaged(&main))?;
        let mut sheets = Vec::new();
        let mut places = HashMap::new();
        let mut parts = HashSet::new();
        for (name, id) in names {
            let found = relations.get(&id);
            let found = found.ok_or_else(|| Error::damaged(&main))?;
            if found.kind != "worksheet" || found.outside {
                continue;
            }
            // What is changed in one of them would change in the other.
            if !parts.insert(key(&found.target)) {
                return Err(Error::damaged(&main));
            }
            let related = package::relations(&mut scan, &directory, &found.target)?;
            let mut heads = Vec::new();
            for table in related.of("table") {
                let entry = directory.find(table);
                let entry = entry.ok_or_else(|| Error::damaged(table))?;
                let bytes = scan.stream.whole(entry, unpacked)?;
                let tree = Tree::own(bytes).ok_or_else(|| Error::damaged(table))?;
                let said = tree.tag(tree.root());
                let without = said.number(b"headerRowCount") == Some(0);
                if let Some(((row, from), (_, to))) = said.get(b"ref").and_then(area)
                    && !without
                {
                    heads.push(((row, from), (row, to)));
                }
            }
            places.entry(name.to_lowercase()).or_insert(sheets.len());
            sheets.push(Sheet {
                name,
                part: found.target.clone(),
                relations: related,
                heads,
                found: None,
                changes: BTreeMap::new(),
                notes: BTreeMap::new(),
                links: BTreeMap::new(),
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
            places,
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

    /// A part of XML, in UTF-8.
    fn text(&self, part: &str) -> Result<Vec<u8>, Error> {
        self.whole(part).map(xml::narrow)
    }

    /// The sheet of a name and what is known of it, for a cell that can be there.
    fn at(&mut self, name: &str, (row, column): Place) -> Result<&mut Sheet, Error> {
        let n = *self
            .places
            .get(&name.to_lowercase())
            .ok_or(Error::NoSheet)?;
        if row == 0 || row > ROWS || column >= 16_384 {
            return Err(bad((row, column), Wrong::Columns));
        }
        let new = match self.sheets.get(n) {
            Some(sheet) if sheet.found.is_none() => {
                let found =
                    one_way(self.text(&sheet.part)?).and_then(|b| Found::of(b, &sheet.heads));
                Some(found.ok_or_else(|| Error::damaged(&sheet.part))?)
            }
            _ => None,
        };
        let sheet = self.sheets.get_mut(n).ok_or(Error::NoSheet)?;
        if new.is_some() {
            sheet.found = new;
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
        let place = (row, column);
        let wrong = |wrong| bad(place, wrong);
        let sheet = self.at(sheet, place)?;
        if let Some(found) = &sheet.found {
            for (areas, is) in [
                (&found.covered, Wrong::Covered),
                (&found.heads, Wrong::Header),
                (&found.arrays, Wrong::Array),
            ] {
                if areas.has(place) {
                    return Err(wrong(is));
                }
            }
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
                    formula = Some(f);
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
        let written = written(&value, formula, from_1904).map_err(wrong)?;
        if style.as_ref().is_some_and(no_format) {
            return Err(wrong(Wrong::Format));
        }
        if let Some(note) = note {
            sheet.note(place, note)?;
        }
        if let Value::Link(_, to) = value {
            sheet.link(place, to)?;
        } else {
            sheet.links.remove(&place);
        }
        let change = sheet.changes.entry(place).or_default();
        change.value = Some(written);
        if style.is_some() {
            change.style = style;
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
        let place = (row, column);
        let sheet = self.at(sheet, place)?;
        if no_format(style) {
            return Err(bad(place, Wrong::Format));
        }
        if let Some(note) = note {
            sheet.note(place, note)?;
        }
        if *style != Style::default() {
            let change = sheet.changes.entry(place).or_default();
            change.style = Some(style.clone());
        }
        Ok(())
    }

    /// Writes the changed file.
    pub fn save<W: Write>(&self, out: W) -> Result<W, Error> {
        let mut new = New::default();
        let mut gone: Vec<String> = Vec::new();
        let mut types: BTreeSet<String> = BTreeSet::new();
        let of = |kind: &str| self.relations.first(kind).map(str::to_owned);
        let changed = self.sheets.iter().any(|s| !s.changes.is_empty());
        // Names that no part has yet.
        let tag = package::unused(&self.directory, "edited");
        let styles_part = of("styles").filter(|p| self.directory.find(p).is_some());
        let mut styles = match &styles_part {
            Some(part) => {
                let bytes = self.text(part)?;
                Tree::own(bytes.clone()).ok_or_else(|| Error::damaged(part))?;
                Styles::new(bytes)
            }
            None => None,
        };
        // Programs that care for no looks write none.
        if styles.is_none() && changed {
            styles = Styles::new(self.plain_looks()?);
        }
        for (n, sheet) in self.sheets.iter().enumerate() {
            let Some(found) = &sheet.found else {
                continue;
            };
            if sheet.changes.is_empty() && sheet.notes.is_empty() {
                continue;
            }
            let mut bytes = if sheet.changes.is_empty() {
                found.bytes.clone()
            } else {
                sheet.rewrite(found, self.unpacked, styles.as_mut())?
            };
            let tag = format!("{tag}-{n}");
            // What is behind the rows is still as it was.
            let rows = bytes.len() - found.behind;
            let mut lines = sheet.linked(found, &tag, rows, &mut bytes)?;
            if !sheet.notes.is_empty() {
                let parts = (&mut new, &mut types, &mut lines);
                self.notes((sheet, found, rows), &tag, &mut bytes, parts)?;
            }
            if !lines.is_empty() {
                let name = relations_of(&sheet.part);
                let before = match self.directory.find(&name) {
                    Some(_) => Some(self.text(&name)?),
                    None => None,
                };
                let empty = || {
                    format!(
                        "{HEAD}<Relationships xmlns=\"{PACKAGE}/relationships\"></Relationships>"
                    )
                };
                new.put(&name, package::add(before.as_deref(), &lines, empty))?;
            }
            new.put(&sheet.part, bytes)?;
        }
        let mut listed = self.text(TYPES)?;
        let relations_part = relations_of(&self.main);
        let mut relations = self.text(&relations_part)?;
        if let Some(styles) = styles.filter(Styles::changed) {
            let part = styles_part.unwrap_or_else(|| {
                // Some programs look for it by this name only.
                let usual = "xl/styles.xml".to_owned();
                let part = if self.directory.find(&usual).is_some() {
                    format!("xl/{tag}-styles.xml")
                } else {
                    usual
                };
                types.insert(format!("<Override PartName=\"/{part}\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml\"/>"));
                let line = format!("<Relationship Id=\"{tag}s\" Type=\"{OFFICE}/styles\" Target=\"/{part}\"/>");
                relations = package::add(Some(&relations), &[line], String::new);
                part
            });
            new.put(&part, styles.written())?;
        }
        if changed {
            // Formulas are reckoned anew when the file is opened, and the order they were reckoned in is found anew.
            let tree = Tree::own(self.whole(&self.main)?);
            let mut tree = tree.ok_or_else(|| Error::damaged(&self.main))?;
            book::reckon(&mut tree);
            new.put(&self.main, tree.written())?;
            if let Some(chain) = of("calcChain") {
                let without = |bytes: Vec<u8>, name: &str, is: &dyn Fn(xml::Tag<'_>) -> bool| {
                    let mut tree = Tree::own(bytes).ok_or_else(|| Error::damaged(name))?;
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
        new.put(&relations_part, relations)?;
        types.insert(package::RELATIONS.to_owned());
        for end in ["vml", "rels"] {
            if package::knows(&listed, end) {
                types.retain(|t| !t.contains(&format!("Extension=\"{end}\"")));
            }
        }
        let types: Vec<String> = types.into_iter().collect();
        new.put(TYPES, package::add(Some(&listed), &types, String::new))?;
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
            let bytes = self.text(&sheet.part)?;
            let mut walk = Walk::default();
            loop {
                match walk.next(&bytes) {
                    None => return Err(Error::damaged(&sheet.part)),
                    Some(Piece::End) => break,
                    Some(Piece::Tag(span)) => {
                        let tag = tag(&bytes, span);
                        let look = match tag.local() {
                            b"c" | b"row" => tag.number(b"s"),
                            b"col" => tag.number(b"style"),
                            _ => None,
                        };
                        most = most.max(look.unwrap_or(0));
                    }
                    Some(Piece::Text(_) | Piece::Raw(_) | Piece::Other(_)) => {}
                }
            }
        }
        let look = "<xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\"/>";
        let looks = look.repeat(most.min(64_000) as usize + 1);
        Ok(format!("{LOOKS}{looks}</cellXfs></styleSheet>").into_bytes())
    }

    /// Puts notes into the parts a sheet has for them, or into new ones.
    fn notes(
        &self,
        (sheet, found, rows): (&Sheet, &Found, usize),
        tag: &str,
        bytes: &mut Vec<u8>,
        (new, types, relations): (&mut New, &mut BTreeSet<String>, &mut Vec<String>),
    ) -> Result<(), Error> {
        let mut relate = |id: &str, kind: &str, part: &str| {
            relations.push(format!(
                "<Relationship Id=\"{id}\" Type=\"{OFFICE}/{kind}\" Target=\"/{part}\"/>"
            ));
        };
        let all = sheet.notes.iter();
        let notes: Vec<Note> = all.map(|((r, c), text)| (*r, *c, text.clone())).collect();
        let mut fresh = notes.clone();
        if let Some(part) = sheet.relations.first("comments") {
            let after = Tree::own(self.whole(part)?).and_then(|tree| with_notes(tree, &notes));
            let (after, known) = after.ok_or_else(|| Error::damaged(part))?;
            // Those that take the place of others have their box already.
            fresh.retain(|(row, column, _)| !known.contains(&(*row, *column)));
            new.put(part, after)?;
        } else {
            let part = format!("xl/{tag}-comments.xml");
            new.put(&part, behind::comments(&notes))?;
            types.insert(format!("<Override PartName=\"/{part}\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.comments+xml\"/>"));
            relate(&format!("{tag}c"), "comments", &part);
        }
        if let Some(id) = &found.boxes {
            let part = sheet.relations.part(id);
            let part = part.ok_or_else(|| Error::damaged(&sheet.part))?;
            let broken = || Error::damaged(part);
            let shapes = String::from_utf8(self.text(part)?).map_err(|_| broken())?;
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
            let end = shapes.rfind("</").ok_or_else(broken)?;
            let (before, close) = shapes.split_at_checked(end).unwrap_or_default();
            let all = [before.as_bytes(), &boxes, close.as_bytes()].concat();
            new.put(part, all)?;
        } else {
            let part = format!("xl/drawings/{tag}.vml");
            let (boxes, _) = behind::boxes(1, &notes);
            new.put(&part, boxes)?;
            types.insert("<Default Extension=\"vml\" ContentType=\"application/vnd.openxmlformats-officedocument.vmlDrawing\"/>".to_owned());
            let id = format!("{tag}v");
            relate(&id, "vmlDrawing", &part);
            let at = place(bytes, rows, "legacyDrawing");
            let at = at.ok_or_else(|| Error::damaged(&sheet.part))?;
            let prefix = &found.prefix;
            let line = format!("<{prefix}legacyDrawing xmlns:r=\"{OFFICE}\" r:id=\"{id}\"/>");
            bytes.splice(at..at, line.into_bytes());
        }
        Ok(())
    }
}

/// Parts that are written anew, by the names that tell them apart, with the names they get.
#[derive(Default)]
struct New(BTreeMap<String, (String, Vec<u8>)>);

impl New {
    /// A part two sheets have together cannot be changed for one of them.
    fn put(&mut self, part: &str, bytes: Vec<u8>) -> Result<(), Error> {
        match self.0.insert(key(part), (part.to_owned(), bytes)) {
            None => Ok(()),
            Some(_) => Err(Error::damaged(part)),
        }
    }
}

/// The least a workbook says of looks, for one that says nothing.
const LOOKS: &str = "<styleSheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><fonts count=\"1\"><font><sz val=\"11\"/><name val=\"Calibri\"/><family val=\"2\"/></font></fonts>\
<fills count=\"2\"><fill><patternFill patternType=\"none\"/></fill><fill><patternFill patternType=\"gray125\"/></fill></fills><borders count=\"1\"><border><left/><right/><top/><bottom/><diagonal/></border></borders>\
<cellStyleXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/></cellStyleXfs><cellXfs>";

fn bad((row, column): Place, wrong: Wrong) -> Error {
    Error::BadValue {
        row: row.into(),
        column,
        wrong,
    }
}

fn no_format(style: &Style) -> bool {
    style.format.as_deref().is_some_and(|f| !formats(f))
}

/// `A1:B2` as two places; a place alone is both.
fn area(text: &[u8]) -> Option<(Place, Place)> {
    let place = |text: &[u8]| {
        let (column, row) = begin(text)?;
        Some((digits(row)?, column))
    };
    let colon = text.iter().position(|b| *b == b':');
    match colon {
        Some(at) => Some((place(text.get(..at)?)?, place(text.get(at + 1..)?)?)),
        None => place(text).map(|p| (p, p)),
    }
}

impl Found {
    /// Goes through a sheet once; None where it is broken.
    fn of(bytes: Vec<u8>, heads: &[(Place, Place)]) -> Option<Self> {
        let mut found = Self::default();
        let mut guide = Guide::new(Whose::Same);
        guide.apart = true;
        let mut walk = Walk::default();
        let mut row = 0;
        loop {
            let span = match walk.own(&bytes, &mut guide)? {
                Piece::Tag(span) => span,
                Piece::End => break,
                Piece::Text(_) | Piece::Raw(_) | Piece::Other(_) => continue,
            };
            let tag = tag(&bytes, span);
            let area = || tag.get(b"ref").and_then(area);
            match tag.local() {
                b"worksheet" if !tag.closes() => {
                    let name = String::from_utf8_lossy(tag.name());
                    found.prefix = name.trim_end_matches("worksheet").to_owned();
                }
                b"sheetData" => {
                    if tag.closes() || tag.empty() {
                        found.behind = bytes.len() - walk.at;
                    }
                    if tag.closes() {
                        found.data.1 = span;
                    } else {
                        found.data = (span, Span::default());
                        found.guide = guide.clone();
                    }
                }
                b"row" if !tag.closes() => {
                    let said = tag.get(b"r").map(digits);
                    let number = said.unwrap_or(Some(row + 1)).filter(|n| *n > row)?;
                    row = number;
                    found
                        .rows
                        .push((number, span.range().start, said.is_some()));
                }
                b"dimension" if !tag.closes() => found.dimension = Some(span),
                b"f" => {
                    if matches!(tag.get(b"t"), Some(b"array" | b"dataTable"))
                        && let Some((first, last)) = area().filter(|(first, last)| first != last)
                    {
                        found.arrays.add(first, last);
                    }
                }
                b"c" if !tag.closes() && !tag.empty() => walk.value(&bytes, &mut guide),
                b"mergeCell" => {
                    if let Some(((top, left), (bottom, right))) = area() {
                        // All but the first cell.
                        if left < right {
                            found.covered.add((top, left + 1), (top, right));
                        }
                        if top < bottom {
                            found.covered.add((top + 1, left), (bottom, right));
                        }
                    }
                }
                b"hyperlink" if !tag.closes() => found.links += 1,
                b"col" => {
                    if let (Some(first), Some(last), Some(look)) =
                        (tag.number(b"min"), tag.number(b"max"), tag.number(b"style"))
                        && first > 0
                    {
                        let columns = (last.saturating_sub(1) as usize, look);
                        found.columns.insert(first as usize - 1, columns);
                    }
                }
                b"legacyDrawing" => found.boxes = Some(tag.text(b"id")?),
                _ => {}
            }
        }
        // Without rows there is no place to put any.
        if found.behind == 0 {
            return None;
        }
        for (first, last) in heads {
            found.heads.add(*first, *last);
        }
        for areas in [&mut found.covered, &mut found.heads, &mut found.arrays] {
            areas.sort();
        }
        found.bytes = bytes;
        Some(found)
    }

    /// The look of a cell that is not there, by its column.
    fn look(&self, column: usize) -> u32 {
        let before = self.columns.range(..=column).next_back();
        before.map_or(
            0,
            |(_, (last, look))| if column <= *last { *look } else { 0 },
        )
    }
}

/// Where an element is to be put that a sheet does not have, from the end of its rows on.
fn place(bytes: &[u8], rows: usize, element: &str) -> Option<usize> {
    let behind = behind(element);
    let mut walk = Walk { at: rows };
    let mut deep = 0;
    loop {
        let from = walk.at;
        let Piece::Tag(span) = walk.next(bytes).filter(|p| *p != Piece::End)? else {
            continue;
        };
        let tag = tag(bytes, span);
        if deep == 0 && (tag.closes() || is_among(behind, tag)) {
            return Some(from);
        }
        if tag.closes() {
            deep -= 1;
        } else if !tag.empty() {
            deep += 1;
        }
    }
}

fn written(value: &Value<'_>, formula: Option<&str>, from_1904: bool) -> Result<Written, Wrong> {
    let mut out = Vec::new();
    let sort = typed(value, from_1904, &mut out);
    let mut written = Written {
        kind: "",
        dated: None,
        formula: None,
        inside: String::new(),
    };
    if let Some(formula) = formula {
        let mut text = Vec::new();
        characters(&kept(formula)?, &mut text);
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
fn with_notes(mut tree: Tree, notes: &[Note]) -> Option<(Vec<u8>, HashSet<Place>)> {
    let root = tree.root();
    let list = tree.child(root, b"commentList")?;
    let name = tree.tag(root).name().to_vec();
    let prefix = String::from_utf8_lossy(name.strip_suffix(b"comments")?).into_owned();
    let mut there: HashMap<Place, u32> = HashMap::new();
    for id in tree.elements(list) {
        if let Some((place, _)) = tree.tag(id).get(b"ref").and_then(area) {
            there.entry(place).or_insert(id);
        }
    }
    let mut known = HashSet::new();
    for (row, column, text) in notes {
        let mut line = Vec::new();
        behind::note(*row, *column, text, &prefix, &mut line);
        let old = there.get(&(*row, *column)).copied();
        tree.insert(list, &line, old.unwrap_or(0));
        if let Some(old) = old {
            known.insert((*row, *column));
            tree.remove(old);
        }
    }
    Some((tree.written(), known))
}

impl Sheet {
    fn note(&mut self, place: Place, text: &str) -> Result<(), Error> {
        if text.encode_utf16().count() > TEXT {
            return Err(bad(place, Wrong::Long));
        }
        self.notes.insert(place, text.to_owned());
        Ok(())
    }

    fn link(&mut self, place: Place, to: &str) -> Result<(), Error> {
        let there = self.found.as_ref().map_or(0, |f| f.links);
        if !leads(to) || there + self.links.len() >= LINKS {
            return Err(bad(place, Wrong::Link));
        }
        self.links.insert(place, to.to_owned());
        Ok(())
    }

    /// Puts the new links behind the rows, in the place of those the same cells had. Gives the lines that say where they lead.
    fn linked(
        &self,
        found: &Found,
        tag: &str,
        rows: usize,
        bytes: &mut Vec<u8>,
    ) -> Result<Vec<String>, Error> {
        if self.links.is_empty() {
            return Ok(Vec::new());
        }
        let prefix = &found.prefix;
        let mut ids: HashMap<&str, usize> = HashMap::new();
        let mut lines = Vec::new();
        let mut all = String::new();
        for ((row, column), to) in &self.links {
            let new = ids.len();
            let id = *ids.entry(to).or_insert_with(|| {
                let mut address = Vec::new();
                xml::escape(to, &mut address);
                let address = String::from_utf8_lossy(&address);
                lines.push(format!("<Relationship Id=\"{tag}l{new}\" Type=\"{OFFICE}/hyperlink\" Target=\"{address}\" TargetMode=\"External\"/>"));
                new
            });
            let _ = write!(
                all,
                "<{prefix}hyperlink xmlns:r=\"{OFFICE}\" ref=\"{}{row}\" r:id=\"{tag}l{id}\"/>",
                letters(*column)
            );
        }
        let behind = behind("hyperlinks");
        let broken = || Error::damaged(&self.part);
        let mut out = bytes.get(..rows).unwrap_or_default().to_vec();
        let mut copied = rows;
        let mut walk = Walk { at: rows };
        let mut deep = 0;
        let mut inside = false;
        loop {
            let from = walk.at;
            let piece = walk.next(bytes).filter(|p| *p != Piece::End);
            let Piece::Tag(span) = piece.ok_or_else(broken)? else {
                continue;
            };
            let tag = crate::tree::tag(bytes, span);
            let old = tag.get(b"ref").and_then(area).filter(|(a, b)| a == b);
            let gone = inside && deep == 1 && old.is_some_and(|(a, _)| self.links.contains_key(&a));
            let list = tag.local() == b"hyperlinks";
            let end = deep == 1 && inside && tag.closes();
            if gone && !tag.closes() {
                out.extend_from_slice(bytes.get(copied..from).unwrap_or_default());
                walk.over(bytes, tag).ok_or_else(broken)?;
                copied = walk.at;
                continue;
            }
            if end
                || (deep == 0 && (tag.closes() || (list && tag.empty()) || is_among(behind, tag)))
            {
                out.extend_from_slice(bytes.get(copied..from).unwrap_or_default());
                copied = from;
                if end {
                    out.extend_from_slice(all.as_bytes());
                } else {
                    out.extend_from_slice(
                        format!("<{prefix}hyperlinks>{all}</{prefix}hyperlinks>").as_bytes(),
                    );
                    if list {
                        copied = walk.at;
                    }
                }
                break;
            }
            if tag.closes() {
                deep -= 1;
            } else if !tag.empty() {
                inside |= deep == 0 && list;
                deep += 1;
            }
        }
        out.extend_from_slice(bytes.get(copied..).unwrap_or_default());
        *bytes = out;
        Ok(lines)
    }

    /// Writes the sheet with its changes: what is between the rows that change is copied.
    fn rewrite(
        &self,
        found: &Found,
        most: u64,
        mut styles: Option<&mut Styles>,
    ) -> Result<Vec<u8>, Error> {
        let broken = || Error::damaged(&self.part);
        let (bytes, prefix) = (found.bytes.as_slice(), found.prefix.as_str());
        let mut out = Vec::with_capacity(bytes.len() + self.changes.len() * 80);
        let mut changes = self.changes.iter().peekable();
        let mut rows = Rows {
            part: &self.part,
            found,
            lost: HashMap::new(),
            left: most,
        };
        let mut copied = 0;
        // What stands there twice or in another order than it should cannot be copied.
        let between = |from: usize, to: usize| bytes.get(from..to).ok_or_else(broken);
        if let Some(span) = found.dimension {
            // Programs that trust it would not see what stands beyond.
            let tag = tag(bytes, span);
            if let Some((first, last)) = tag.get(b"ref").and_then(area) {
                let grown = self.grown(first, last);
                out.extend_from_slice(between(copied, span.range().start)?);
                copied = span.range().end;
                out.extend_from_slice(format!("<{prefix}dimension ref=\"{grown}\"").as_bytes());
                out.extend_from_slice(if tag.empty() { b"/>" } else { b">" });
            }
        }
        let mut guide = found.guide.clone();
        for (row, at, said) in &found.rows {
            let next = changes.peek().map(|((r, _), _)| *r);
            // A row without its number would be another once one is put before it.
            if *said && next.is_none_or(|n| n > *row) && rows.lost.is_empty() {
                continue;
            }
            let mut walk = Walk { at: *at };
            let Some(Piece::Tag(span)) = walk.own(bytes, &mut guide) else {
                return Err(broken());
            };
            let tag = tag(bytes, span);
            out.extend_from_slice(between(copied, *at)?);
            while let Some((before, _)) = changes.peek().map(|(p, _)| **p).filter(|p| p.0 < *row) {
                rows.fresh(before, &mut changes, styles.as_deref_mut(), &mut out)?;
            }
            out.extend_from_slice(format!("<{prefix}row r=\"{row}\"").as_bytes());
            for (name, value) in tag.attributes() {
                // `spans` says how far the row went.
                if !matches!(name, b"r" | b"spans") {
                    attribute(name, value, &mut out);
                }
            }
            out.push(b'>');
            let look = tag.yes(b"customFormat", false);
            let look = tag.number(b"s").filter(|_| look);
            let styles = styles.as_deref_mut();
            if tag.empty() {
                let end = (*row, usize::MAX);
                rows.rest(end, look, &mut changes, styles, &mut out)?;
            } else {
                let walks = (&mut walk, &mut guide);
                rows.old((*row, look), walks, &mut changes, styles, &mut out)?;
            }
            out.extend_from_slice(format!("</{prefix}row>").as_bytes());
            copied = walk.at;
        }
        let (first, last) = found.data;
        if changes.peek().is_some() {
            let alone = last.is_empty();
            let at = if alone { first } else { last };
            out.extend_from_slice(between(copied, at.range().start)?);
            copied = at.range().end;
            if alone {
                out.extend_from_slice(format!("<{prefix}sheetData>").as_bytes());
            }
            while let Some((number, _)) = changes.peek().map(|(p, _)| **p) {
                rows.fresh(number, &mut changes, styles.as_deref_mut(), &mut out)?;
            }
            out.extend_from_slice(format!("</{prefix}sheetData>").as_bytes());
        }
        out.extend_from_slice(between(copied, bytes.len())?);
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
    found: &'p Found,
    /// Formulas that others share and that are gone: those have to be written out.
    lost: HashMap<u32, (Place, Vec<Bit>)>,
    /// How many letters that may still make.
    left: u64,
}

impl Rows<'_> {
    /// A row that was not there.
    fn fresh(
        &mut self,
        row: u32,
        changes: &mut Changes<'_>,
        styles: Option<&mut Styles>,
        out: &mut Vec<u8>,
    ) -> Result<(), Error> {
        let prefix = &self.found.prefix;
        out.extend_from_slice(format!("<{prefix}row r=\"{row}\">").as_bytes());
        self.rest((row, usize::MAX), None, changes, styles, out)?;
        out.extend_from_slice(format!("</{prefix}row>").as_bytes());
        Ok(())
    }

    /// The cells before a place of a row that were not there. They look as their row does, or as their column.
    fn rest(
        &mut self,
        (row, end): Place,
        look: Option<u32>,
        changes: &mut Changes<'_>,
        mut styles: Option<&mut Styles>,
        out: &mut Vec<u8>,
    ) -> Result<(), Error> {
        while let Some((place, change)) = changes.next_if(|(p, _)| p.0 == row && p.1 < end) {
            let look = look.unwrap_or_else(|| self.found.look(place.1));
            self.cell(*place, Err(look), change, styles.as_deref_mut(), out)?;
        }
        Ok(())
    }

    /// A row that is there: the cells that do not change are copied.
    fn old(
        &mut self,
        (row, look): (u32, Option<u32>),
        (walk, guide): (&mut Walk, &mut Guide),
        changes: &mut Changes<'_>,
        mut styles: Option<&mut Styles>,
        out: &mut Vec<u8>,
    ) -> Result<(), Error> {
        let broken = || Error::damaged(self.part);
        let bytes = self.found.bytes.as_slice();
        let mut next = 0;
        loop {
            let from = walk.at;
            let first = match walk.own(bytes, guide).ok_or_else(broken)? {
                Piece::Tag(span) => tag(bytes, span),
                Piece::Other(span) => {
                    out.extend_from_slice(span.of(bytes));
                    continue;
                }
                Piece::End => return Err(broken()),
                Piece::Text(_) | Piece::Raw(_) => continue,
            };
            if first.closes() {
                break;
            }
            // Goes to the end of the element, whatever it is.
            let mut deep = u32::from(!first.empty());
            let mut formula: Option<(xml::Tag<'_>, String)> = None;
            let mut inside = false;
            // Where the formula ends.
            let mut behind = from;
            while deep > 0 {
                match walk.own(bytes, guide).ok_or_else(broken)? {
                    Piece::Tag(span) => {
                        let inner = tag(bytes, span);
                        let is = deep == 1 + u32::from(inside) && inner.local() == b"f";
                        if inner.closes() {
                            deep -= 1;
                        } else {
                            deep += u32::from(!inner.empty());
                        }
                        if is {
                            inside = !inner.closes() && !inner.empty();
                            behind = walk.at;
                            if !inner.closes() {
                                formula = Some((inner, String::new()));
                            }
                        }
                    }
                    Piece::Text(span) => {
                        if let Some((_, text)) = formula.as_mut().filter(|_| inside)
                            && !xml::unescape(span.of(bytes), text)
                        {
                            return Err(broken());
                        }
                    }
                    Piece::Raw(span) => {
                        if let Some((_, text)) = formula.as_mut().filter(|_| inside) {
                            text.push_str(&String::from_utf8_lossy(span.of(bytes)));
                        }
                    }
                    Piece::End => return Err(broken()),
                    Piece::Other(_) => {}
                }
            }
            if first.local() != b"c" {
                out.extend_from_slice(bytes.get(from..walk.at).unwrap_or_default());
                continue;
            }
            let said = first
                .get(b"r")
                .map(|r| column_of(r, row).ok_or_else(broken));
            let column = said.transpose()?.unwrap_or(next);
            // Two cells of one name, or one before another it should follow: what is put between them would be anywhere.
            if column < next {
                return Err(broken());
            }
            next = column + 1;
            let place = (row, column);
            self.rest(place, look, changes, styles.as_deref_mut(), out)?;
            let change = changes.next_if(|(p, _)| **p == place).map(|(_, c)| c);
            let old = Old {
                first,
                whole: bytes.get(from..walk.at).unwrap_or_default(),
                behind: bytes.get(behind..walk.at).unwrap_or_default(),
                formula,
            };
            match change {
                Some(change) => self.cell(place, Ok(&old), change, styles.as_deref_mut(), out)?,
                None => self.copy(place, &old, out)?,
            }
        }
        self.rest((row, usize::MAX), look, changes, styles, out)
    }

    /// The formula of a cell that shares it with one that is gone.
    fn own_formula(&mut self, (row, column): Place, old: &Old<'_>) -> Option<String> {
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
    fn copy(&mut self, place: Place, old: &Old<'_>, out: &mut Vec<u8>) -> Result<(), Error> {
        let prefix = &self.found.prefix;
        let formula = self.own_formula(place, old);
        // Thousands may share a long one.
        let long = formula.as_ref().map_or(0, |f| f.len() as u64);
        self.left = self
            .left
            .checked_sub(long)
            .ok_or(Error::TooLarge(Limit::Unpacked))?;
        if formula.is_none() && old.first.get(b"r").is_some() {
            out.extend_from_slice(old.whole);
            return Ok(());
        }
        self.open(place, old.first, &[], out);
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
        Ok(())
    }

    /// The first tag of a cell with other attributes than it had.
    fn open(
        &self,
        (row, column): Place,
        old: xml::Tag<'_>,
        other: &[(&str, String)],
        out: &mut Vec<u8>,
    ) {
        let prefix = &self.found.prefix;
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
        // Or how it looks where there is none yet.
        old: Result<&Old<'_>, u32>,
        change: &Change,
        styles: Option<&mut Styles>,
        out: &mut Vec<u8>,
    ) -> Result<(), Error> {
        let prefix = &self.found.prefix;
        let nothing = xml::Tag(b"c/");
        let first = old.map_or(nothing, |o| o.first);
        let mut style = match old {
            Ok(old) => old.first.number(b"s").unwrap_or(0),
            Err(look) => look,
        };
        if let Some(styles) = styles {
            let dated = change.value.as_ref().and_then(|v| v.dated);
            style = styles.of_value(style, dated);
            if let Some(over) = &change.style {
                style = styles
                    .styled(style, over)
                    .ok_or_else(|| bad(place, Wrong::Styles))?;
            }
        }
        let look = if style > 0 {
            style.to_string()
        } else {
            String::new()
        };
        let Some(value) = &change.value else {
            // Only how it looks changes.
            let Ok(old) = old else {
                self.open(place, nothing, &[("s", look)], out);
                out.pop();
                out.extend_from_slice(b"/>");
                return Ok(());
            };
            let mut head = Vec::new();
            self.open(place, first, &[("s", look)], &mut head);
            let mut whole = Vec::new();
            self.copy(place, old, &mut whole)?;
            let end = xml::tag_end(&whole, &mut 0, &mut 0).unwrap_or(0);
            if first.empty() {
                head.pop();
                head.extend_from_slice(b"/>");
            }
            out.extend_from_slice(&head);
            out.extend_from_slice(whole.get(end + 1..).unwrap_or_default());
            return Ok(());
        };
        if let Some((said, text)) = old.ok().and_then(|o| o.formula.as_ref())
            && said.get(b"t") == Some(b"shared")
            && !text.is_empty()
            && let Some(n) = said.number(b"si")
        {
            let bits = formula::parse(text, &|_| Some(0));
            self.lost.insert(n, (place, bits));
        }
        // `cm` and `vm` say something of the value that is gone.
        let gone = |n| (n, String::new());
        let kind = ("t", value.kind.to_owned());
        self.open(
            place,
            first,
            &[("s", look), kind, gone("cm"), gone("vm")],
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
