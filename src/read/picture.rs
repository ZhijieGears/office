//! Pictures of a sheet: those that lie on it, and those that are put into a cell.

use std::collections::HashMap;
use std::io::{Read, Seek};
use std::sync::Arc;

use super::book::{Book, letters};
use crate::error::{Error, Limit};
use crate::package::{self, Relation};
use crate::picture::Look;
use crate::scan::Token;
use crate::xml::digits;

/// A picture in a sheet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    /// The row its upper left corner is in, from 1.
    pub row: u32,
    /// The column, from 0.
    pub column: usize,
    /// What people wrote about it, or what it is called.
    pub name: String,
    /// What a file of it ends with: `png`, `jpeg`, `emf`.
    pub extension: String,
    /// The file itself; the same one where a picture is there several times.
    pub bytes: Arc<[u8]>,
}

/// The bytes of the media read so far, by the name of their part.
struct Media {
    all: HashMap<String, Arc<[u8]>>,
    left: u64,
}

impl Media {
    fn picture<R: Read + Seek>(
        &mut self,
        book: &mut Book<R>,
        part: &str,
        (row, column): (u32, usize),
        name: String,
    ) -> Result<Option<Picture>, Error> {
        let bytes = if let Some(bytes) = self.all.get(part) {
            bytes.clone()
        } else {
            let Some(entry) = book.directory.find(part) else {
                return Ok(None);
            };
            if entry.size > self.left {
                return Err(Error::TooLarge(Limit::Pictures));
            }
            let bytes: Arc<[u8]> = book.scan.stream.whole(entry, self.left)?.into();
            self.left -= bytes.len() as u64;
            self.all.insert(part.to_owned(), bytes.clone());
            bytes
        };
        let extension = Look::of(&bytes).map_or_else(
            || part.rsplit_once('.').map_or("", |(_, e)| e).to_lowercase(),
            |l| l.format.extension().to_owned(),
        );
        Ok(Some(Picture {
            row,
            column,
            name,
            extension,
            bytes,
        }))
    }
}

/// A picture that is named in a part with drawings: its cell, its name, its relation.
struct Named {
    row: u32,
    column: usize,
    name: String,
    id: String,
}

fn target<'r>(relations: &'r [Relation], id: &str) -> Option<&'r str> {
    let found = relations.iter().find(|r| r.id == id && !r.outside);
    found.map(|r| r.target.as_str())
}

/// All pictures of a part with drawings. What has no cell stands at the first.
fn named<R: Read + Seek>(book: &mut Book<R>, part: &str) -> Result<Vec<Named>, Error> {
    let mut all = Vec::new();
    let Some(entry) = book.directory.find(part) else {
        return Ok(all);
    };
    let scan = &mut book.scan;
    scan.open(entry)?;
    let (mut row, mut column) = (0, 0);
    let mut name = String::new();
    let mut from = false;
    // What the text to come is: a column or a row.
    let mut wanted = b' ';
    loop {
        match scan.next()? {
            Token::Tag => {
                let tag = scan.tag();
                match (tag.local(), tag.closes()) {
                    (b"twoCellAnchor" | b"oneCellAnchor" | b"absoluteAnchor", false) => {
                        (row, column) = (0, 0);
                    }
                    (b"from", closes) => from = !closes,
                    (b"col", false) if from => wanted = b'c',
                    (b"row", false) if from => wanted = b'r',
                    (b"cNvPr", false) => {
                        let said = tag.text(b"descr").filter(|d| !d.trim().is_empty());
                        name = said.or_else(|| tag.text(b"name")).unwrap_or_default();
                    }
                    (b"blip", false) => {
                        if let Some(id) = tag.text(b"embed") {
                            all.push(Named {
                                row: row + 1,
                                column: column as usize,
                                name: name.clone(),
                                id,
                            });
                        }
                    }
                    _ => {}
                }
            }
            Token::Text if wanted != b' ' => {
                let n = digits(scan.bytes().trim_ascii()).unwrap_or(0);
                *(if wanted == b'c' {
                    &mut column
                } else {
                    &mut row
                }) = n;
                wanted = b' ';
            }
            Token::Text | Token::Raw => {}
            Token::End => return Ok(all),
        }
    }
}

pub(super) fn pictures<R: Read + Seek>(
    book: &mut Book<R>,
    most: u64,
) -> Result<Vec<Picture>, Error> {
    let mut media = Media {
        all: HashMap::new(),
        left: most,
    };
    let mut all = Vec::new();
    let sheet = book.part().to_owned();
    let relations = package::relations(&mut book.scan, &book.directory, &sheet)?;
    for drawing in relations
        .iter()
        .filter(|r| r.kind == "drawing" && !r.outside)
    {
        let related = package::relations(&mut book.scan, &book.directory, &drawing.target)?;
        for one in named(book, &drawing.target)? {
            if let Some(part) = target(&related, &one.id) {
                all.extend(media.picture(book, part, (one.row, one.column), one.name)?);
            }
        }
    }
    let rich = rich(book)?;
    let cells = cells(book)?;
    if !rich.is_empty() || !cells.is_empty() {
        for (at, what) in within(book, &sheet)? {
            let found = match &what {
                Within::Rich(n) => rich.get(n).map(|part| (part, String::new())),
                Within::Named(id) => cells.get(id).map(|(part, name)| (part, name.clone())),
            };
            if let Some((part, name)) = found {
                all.extend(media.picture(book, part, at, name)?);
            }
        }
    }
    all.sort_by_key(|p| (p.row, p.column));
    Ok(all)
}

/// A row from 1 and a column from 0.
type Cell = (u32, usize);

/// How a cell says that a picture is in it.
enum Within {
    /// By the number of its metadata, from 1: Excel.
    Rich(u32),
    /// By a name in a formula: WPS Office.
    Named(String),
}

fn within<R: Read + Seek>(book: &mut Book<R>, sheet: &str) -> Result<Vec<(Cell, Within)>, Error> {
    let mut all = Vec::new();
    let Some(entry) = book.directory.find(sheet) else {
        return Ok(all);
    };
    let scan = &mut book.scan;
    scan.open(entry)?;
    let (mut row, mut next) = (0, 0);
    let mut formula = false;
    loop {
        match scan.next()? {
            Token::Tag => {
                let tag = scan.tag();
                match (tag.local(), tag.closes()) {
                    (b"row", false) => {
                        row = tag.number(b"r").unwrap_or(row + 1);
                        next = 0;
                    }
                    (b"c", false) => {
                        let column = tag.get(b"r").and_then(letters).map_or(next, |(c, _)| c);
                        next = column + 1;
                        if let Some(n) = tag.number(b"vm") {
                            all.push(((row, column), Within::Rich(n)));
                        }
                    }
                    (b"f", closes) => formula = !closes && !tag.empty(),
                    _ => {}
                }
            }
            Token::Text if formula => {
                let text = String::from_utf8_lossy(scan.bytes());
                // _xlfn.DISPIMG("ID_…",1), its quotes as they are or as entities.
                let name = text.split_once("DISPIMG(").map(|(_, rest)| {
                    let rest = rest.trim_start_matches("&quot;").trim_start_matches('"');
                    let end = rest.find(['"', '&', ',', ')']).unwrap_or(rest.len());
                    rest.get(..end).unwrap_or_default().to_owned()
                });
                if let Some(name) = name {
                    all.push(((row, next.saturating_sub(1)), Within::Named(name)));
                }
            }
            Token::Text | Token::Raw => {}
            Token::End => return Ok(all),
        }
    }
}

/// The pictures WPS Office keeps for cells: by their name, the part and what is said of them.
fn cells<R: Read + Seek>(book: &mut Book<R>) -> Result<HashMap<String, (String, String)>, Error> {
    let mut all = HashMap::new();
    let part = book.related("cellImage");
    let Some(part) = part.or_else(|| {
        let usual = "xl/cellimages.xml";
        book.directory.find(usual).map(|_| usual.to_owned())
    }) else {
        return Ok(all);
    };
    let relations = package::relations(&mut book.scan, &book.directory, &part)?;
    let Some(entry) = book.directory.find(&part) else {
        return Ok(all);
    };
    let scan = &mut book.scan;
    scan.open(entry)?;
    let (mut name, mut said) = (String::new(), String::new());
    loop {
        match scan.next()? {
            Token::Tag => {
                let tag = scan.tag();
                match tag.local() {
                    b"cNvPr" if !tag.closes() => {
                        name = tag.text(b"name").unwrap_or_default();
                        said = tag.text(b"descr").unwrap_or_default();
                    }
                    b"blip" if !tag.closes() => {
                        let id = tag.text(b"embed").unwrap_or_default();
                        if let Some(part) = target(&relations, &id) {
                            all.insert(name.clone(), (part.to_owned(), said.clone()));
                        }
                    }
                    _ => {}
                }
            }
            Token::Text | Token::Raw => {}
            Token::End => return Ok(all),
        }
    }
}

/// The pictures Excel keeps for cells, by the number a cell gives ([MS-XLSX] 2.2.4 and 2.2.8): over the metadata of values, the rich values and their relations.
fn rich<R: Read + Seek>(book: &mut Book<R>) -> Result<HashMap<u32, String>, Error> {
    let mut all = HashMap::new();
    let parts = [
        "sheetMetadata",
        "rdRichValue",
        "rdRichValueStructure",
        "richValueRel",
    ]
    .map(|kind| book.related(kind));
    let [
        Some(metadata),
        Some(values),
        Some(structures),
        Some(related),
    ] = parts
    else {
        return Ok(all);
    };
    let relations = package::relations(&mut book.scan, &book.directory, &related)?;
    let mut tags = |part: &str, names: &[&[u8]]| -> Result<Vec<Tagged>, Error> {
        let mut found = Vec::new();
        let Some(entry) = book.directory.find(part) else {
            return Ok(found);
        };
        let scan = &mut book.scan;
        scan.open(entry)?;
        loop {
            match scan.next()? {
                Token::Tag => {
                    let tag = scan.tag();
                    if names.contains(&tag.local()) {
                        let number = |name: &[u8]| tag.number(name);
                        found.push(Tagged {
                            name: tag.local().to_vec(),
                            closes: tag.closes(),
                            n: number(b"v").or(number(b"i")).or(number(b"s")),
                            text: tag
                                .text(b"n")
                                .or_else(|| tag.text(b"name"))
                                .or_else(|| tag.text(b"id")),
                        });
                    }
                }
                Token::Text => {
                    if let Some(last) = found.last_mut().filter(|t| t.name == b"v" && !t.closes) {
                        last.n = digits(scan.bytes().trim_ascii());
                    }
                }
                Token::Raw => {}
                Token::End => return Ok(found),
            }
        }
    };
    // Which place of a rich value of each structure names the picture.
    let mut places: Vec<Option<usize>> = Vec::new();
    let mut key = 0;
    for tag in tags(&structures, &[b"s", b"k"])?
        .iter()
        .filter(|t| !t.closes)
    {
        if tag.name == b"s" {
            places.push(None);
            key = 0;
        } else {
            if tag.text.as_deref() == Some("_rvRel:LocalImageIdentifier")
                && let Some(last) = places.last_mut()
            {
                *last = Some(key);
            }
            key += 1;
        }
    }
    let mut rich: Vec<Option<u32>> = Vec::new();
    let (mut place, mut at) = (None, 0);
    for tag in tags(&values, &[b"rv", b"v"])?.iter().filter(|t| !t.closes) {
        if tag.name == b"rv" {
            rich.push(None);
            place = places.get(tag.n.unwrap_or(0) as usize).copied().flatten();
            at = 0;
        } else {
            if place == Some(at)
                && let Some(last) = rich.last_mut()
            {
                *last = tag.n;
            }
            at += 1;
        }
    }
    let ids = tags(&related, &[b"rel"])?;
    let ids: Vec<&Tagged> = ids.iter().filter(|t| !t.closes).collect();
    let (mut inside, mut future, mut cells) = (0, Vec::new(), Vec::new());
    for tag in tags(
        &metadata,
        &[b"futureMetadata", b"valueMetadata", b"rvb", b"rc"],
    )? {
        match tag.name.as_slice() {
            b"futureMetadata" => inside = u8::from(!tag.closes),
            b"valueMetadata" => inside = if tag.closes { 0 } else { 2 },
            b"rvb" if inside == 1 && !tag.closes => future.push(tag.n.unwrap_or(u32::MAX)),
            b"rc" if inside == 2 && !tag.closes => cells.push(tag.n.unwrap_or(u32::MAX)),
            _ => {}
        }
    }
    for (n, cell) in (1..).zip(cells) {
        let found = future
            .get(cell as usize)
            .and_then(|v| rich.get(*v as usize).copied().flatten())
            .and_then(|r| ids.get(r as usize))
            .and_then(|t| target(&relations, t.text.as_deref()?));
        if let Some(part) = found {
            all.insert(n, part.to_owned());
        }
    }
    Ok(all)
}

/// What is wanted of a tag: one number and one text.
struct Tagged {
    name: Vec<u8>,
    closes: bool,
    n: Option<u32>,
    text: Option<String>,
}
