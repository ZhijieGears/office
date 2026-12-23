//! What the parts of an Office file say of each other.

use std::collections::{HashMap, HashSet};
use std::io::{Read, Seek};

use crate::error::Error;
use crate::scan::{Scan, Token};
use crate::tree::{Piece, Tree, Walk, What, tag};
use crate::xml::Whose;
use crate::zip::{Directory, key};

/// A line from one part to another.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Relation {
    pub id: String,
    /// The last word of its type: `worksheet`, `image`.
    pub kind: String,
    /// The part, or an address outside the file.
    pub target: String,
    pub outside: bool,
}

/// The part that holds the relations of another.
pub(crate) fn relations_of(part: &str) -> String {
    let (folder, name) = part.rsplit_once('/').unwrap_or(("", part));
    let slash = if folder.is_empty() { "" } else { "/" };
    format!("{folder}{slash}_rels/{name}.rels")
}

/// A target as the name of a part, seen from the part that names it.
pub(crate) fn resolve(from: &str, target: &str) -> String {
    let target = target.replace('\\', "/");
    let mut path: Vec<&str> = if target.starts_with('/') {
        Vec::new()
    } else {
        from.rsplit_once('/')
            .map_or_else(Vec::new, |(folder, _)| folder.split('/').collect())
    };
    for step in target.split('/') {
        match step {
            "" | "." => {}
            ".." => {
                path.pop();
            }
            _ => path.push(step),
        }
    }
    path.join("/")
}

/// All relations of a part, in their order.
#[derive(Clone, Debug, Default)]
pub(crate) struct Relations {
    pub all: Vec<Relation>,
    places: HashMap<String, usize>,
}

impl Relations {
    pub fn get(&self, id: &str) -> Option<&Relation> {
        self.all.get(*self.places.get(id)?)
    }

    /// The part a relation leads to; none where it leads out of the file.
    pub fn part(&self, id: &str) -> Option<&str> {
        let found = self.get(id).filter(|r| !r.outside);
        found.map(|r| r.target.as_str())
    }

    /// The first part of a kind.
    pub fn first(&self, kind: &str) -> Option<&str> {
        self.of(kind).next()
    }

    /// All parts of a kind.
    pub fn of(&self, kind: &str) -> impl Iterator<Item = &str> {
        let all = self.all.iter();
        all.filter(move |r| r.kind == kind && !r.outside)
            .map(|r| r.target.as_str())
    }
}

/// The relations of a part; none where it has no such part.
pub(crate) fn relations<R: Read + Seek>(
    scan: &mut Scan<R>,
    directory: &Directory,
    part: &str,
) -> Result<Relations, Error> {
    let mut all = Relations::default();
    let Some(entry) = directory.find(&relations_of(part)) else {
        return Ok(all);
    };
    scan.open(entry, Whose::Same)?;
    loop {
        match scan.next()? {
            Token::Tag if scan.tag().local() == b"Relationship" && !scan.tag().closes() => {
                let tag = scan.tag();
                let outside = tag.get(b"TargetMode") == Some(b"External");
                let (Some(id), Some(kind), Some(target)) =
                    (tag.text(b"Id"), tag.text(b"Type"), tag.text(b"Target"))
                else {
                    return Err(scan.stream.damaged());
                };
                all.places.entry(id.clone()).or_insert(all.all.len());
                all.all.push(Relation {
                    id,
                    kind: kind.rsplit('/').next().unwrap_or_default().to_owned(),
                    target: if outside {
                        target
                    } else {
                        resolve(part, &target)
                    },
                    outside,
                });
            }
            Token::End => return Ok(all),
            Token::Tag | Token::Text | Token::Raw => {}
        }
    }
}

/// The type of a part's content, by [Content_Types].xml: said for the part, or for how its name ends.
#[derive(Debug, Default)]
pub(crate) struct Types {
    parts: Vec<(String, String)>,
    ends: Vec<(String, String)>,
}

/// What parts with relations are, for files that say it only of those they have.
pub(crate) const RELATIONS: &str = "<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>";

pub(crate) const TYPES: &str = "[Content_Types].xml";

impl Types {
    pub fn read<R: Read + Seek>(
        scan: &mut Scan<R>,
        directory: &Directory,
    ) -> Result<Option<Self>, Error> {
        let Some(entry) = directory.find(TYPES) else {
            return Ok(None);
        };
        scan.open(entry, Whose::Same)?;
        let mut types = Self::default();
        loop {
            match scan.next()? {
                Token::Tag => {
                    let tag = scan.tag();
                    if tag.closes() {
                        continue;
                    }
                    let (list, name) = match tag.local() {
                        b"Override" => (&mut types.parts, tag.text(b"PartName")),
                        b"Default" => (&mut types.ends, tag.text(b"Extension")),
                        _ => continue,
                    };
                    let (Some(name), Some(kind)) = (name, tag.text(b"ContentType")) else {
                        return Err(scan.stream.damaged());
                    };
                    list.push((key(&name), kind.to_ascii_lowercase()));
                }
                Token::End => return Ok(Some(types)),
                Token::Text | Token::Raw => {}
            }
        }
    }

    pub fn of(&self, part: &str) -> &str {
        let part = key(part);
        let end = part.rsplit_once('.').map_or("", |(_, end)| end);
        let said = self.parts.iter().find(|(name, _)| *name == part);
        said.or_else(|| self.ends.iter().find(|(name, _)| name == end))
            .map_or("", |(_, kind)| kind)
    }
}

/// The part an Office file is about.
pub(crate) fn main_part<R: Read + Seek>(
    scan: &mut Scan<R>,
    directory: &Directory,
) -> Result<Option<String>, Error> {
    let relations = relations(scan, directory, "")?;
    Ok(relations.first("officeDocument").map(str::to_owned))
}

/// The beginning of names no part has: a file that was made so once may be taken again.
#[cfg(any(feature = "edit", feature = "template"))]
pub(crate) fn unused(directory: &Directory, tag: &str) -> String {
    let begin = format!("/{tag}");
    let mut used = HashSet::new();
    for entry in &directory.entries {
        for (at, _) in entry.name.match_indices(&begin) {
            let rest = entry.name.get(at + begin.len()..).unwrap_or_default();
            let end = rest.find(|c: char| !c.is_ascii_digit());
            used.extend(
                rest.get(..end.unwrap_or(rest.len()))
                    .and_then(|n| n.parse::<u32>().ok()),
            );
        }
    }
    let n = (0..).find(|n| !used.contains(n)).unwrap_or(0);
    format!("{tag}{n}")
}

/// Whether the types say what parts are whose names end so.
pub(crate) fn knows(types: &[u8], end: &str) -> bool {
    let mut walk = Walk::default();
    while let Some(piece) = walk.next(types) {
        match piece {
            Piece::Tag(span) => {
                let tag = tag(types, span);
                let same = |e: String| e.eq_ignore_ascii_case(end);
                if tag.local() == b"Default" && tag.text(b"Extension").is_some_and(same) {
                    return true;
                }
            }
            Piece::End => break,
            Piece::Text(_) | Piece::Raw(_) | Piece::Other(_) => {}
        }
    }
    false
}

/// Puts lines before the end of a part that lists things.
pub(crate) fn add(before: Option<&[u8]>, lines: &[String], empty: impl Fn() -> String) -> Vec<u8> {
    let before = before.map_or_else(|| empty().into_bytes(), <[u8]>::to_vec);
    if lines.is_empty() {
        return before;
    }
    let Some(tree) = Tree::parse(before.clone()) else {
        return before;
    };
    let root = tree.root();
    let name = tree.tag(root).name().to_vec();
    let prefix = name
        .get(..name.len() - tree.local(root).len())
        .unwrap_or_default();
    let prefix = String::from_utf8_lossy(prefix).into_owned();
    let mut out = Vec::with_capacity(before.len() + 200 * lines.len());
    let open = match tree.what(root) {
        What::Element(open, _) => open.of(&tree.bytes),
        What::Text(_) | What::Bytes(_) | What::Slot(_) | What::Section(_) | What::Gone => b"",
    };
    out.extend_from_slice(crate::write::HEAD.as_bytes());
    // One without anything in it closes itself.
    let open = open
        .strip_suffix(b"/>")
        .unwrap_or_else(|| open.strip_suffix(b">").unwrap_or(open));
    out.extend_from_slice(open);
    out.push(b'>');
    tree.write_inside(root, &mut out);
    for line in lines {
        out.push(b'<');
        out.extend_from_slice(prefix.as_bytes());
        out.extend_from_slice(line.strip_prefix('<').unwrap_or(line).as_bytes());
    }
    out.extend_from_slice(b"</");
    out.extend_from_slice(&name);
    out.push(b'>');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_are_seen_from_the_part_that_names_them() {
        assert_eq!(
            resolve("xl/workbook.xml", "worksheets/s1.xml"),
            "xl/worksheets/s1.xml"
        );
        assert_eq!(
            resolve("xl/worksheets/s1.xml", "../media/a.png"),
            "xl/media/a.png"
        );
        assert_eq!(
            resolve("xl/workbook.xml", "/xl/styles.xml"),
            "xl/styles.xml"
        );
        assert_eq!(resolve("", "xl/workbook.xml"), "xl/workbook.xml");
        assert_eq!(resolve("a/b.xml", "../../../etc"), "etc");
        assert_eq!(relations_of(""), "_rels/.rels");
        assert_eq!(
            relations_of("xl/workbook.xml"),
            "xl/_rels/workbook.xml.rels"
        );
    }
}
