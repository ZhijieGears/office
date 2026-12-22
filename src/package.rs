//! What the parts of an Office file say of each other.

use std::io::{Read, Seek};

use crate::error::Error;
use crate::scan::{Scan, Token};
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

/// The relations of a part; none where it has no such part.
pub(crate) fn relations<R: Read + Seek>(
    scan: &mut Scan<R>,
    directory: &Directory,
    part: &str,
) -> Result<Vec<Relation>, Error> {
    let mut all = Vec::new();
    let Some(entry) = directory.find(&relations_of(part)) else {
        return Ok(all);
    };
    scan.open(entry)?;
    loop {
        match scan.next()? {
            Token::Tag if scan.tag().local() == b"Relationship" => {
                let tag = scan.tag();
                let outside = tag.get(b"TargetMode") == Some(b"External");
                let (Some(id), Some(kind), Some(target)) =
                    (tag.text(b"Id"), tag.text(b"Type"), tag.text(b"Target"))
                else {
                    return Err(scan.stream.damaged());
                };
                all.push(Relation {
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

pub(crate) const TYPES: &str = "[Content_Types].xml";

impl Types {
    pub fn read<R: Read + Seek>(
        scan: &mut Scan<R>,
        directory: &Directory,
    ) -> Result<Option<Self>, Error> {
        let Some(entry) = directory.find(TYPES) else {
            return Ok(None);
        };
        scan.open(entry)?;
        let mut types = Self::default();
        loop {
            match scan.next()? {
                Token::Tag => {
                    let tag = scan.tag();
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
    let main = relations
        .into_iter()
        .find(|r| r.kind == "officeDocument" && !r.outside);
    Ok(main.map(|r| r.target))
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
