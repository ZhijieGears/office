//! Word documents and PowerPoint presentations as text: what stands in them, in its order, and what it is.

mod letters;
mod show;
mod slides;
mod walk;
mod word;

use std::collections::HashMap;
use std::io::Cursor;
use std::sync::Arc;

use jiff::civil::DateTime;

use crate::error::{Error, Limit};
use crate::kind::{self, Kind};
use crate::package::{self, Relations};
use crate::picture::Look;
use crate::scan::{Scan, Token};
use crate::xml::{self, Whose};
use crate::zip::{Directory, Stream};

/// How to read a document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DocumentOptions {
    /// Takes the text as it was before the tracked changes. Else it is as if all of them were accepted.
    pub original: bool,
    /// Reads the pictures themselves as well, not only what is said of them.
    pub pictures: bool,
    /// Bytes all parts that are read may have, unpacked.
    pub unpacked: u64,
}

impl Default for DocumentOptions {
    fn default() -> Self {
        Self {
            original: false,
            pictures: false,
            unpacked: 256 << 20,
        }
    }
}

/// What is in a document.
#[derive(Clone, Debug, PartialEq)]
pub struct Document {
    /// Which kind of file it was.
    pub kind: Kind,
    /// Its title, from the properties of the file: often empty, or that of the file it was once made from.
    pub title: String,
    /// Who made it, from there too.
    pub creator: String,
    /// When it was made, in UTC.
    pub created: Option<DateTime>,
    /// When it was changed last, in UTC.
    pub changed: Option<DateTime>,
    /// The text itself, in its order.
    pub blocks: Vec<Block>,
    /// What stands above the pages, each once however many sections have it.
    pub headers: Vec<String>,
    /// What stands below them.
    pub footers: Vec<String>,
    /// The notes at the foot of the pages and at the end, in the order they are referred to.
    pub notes: Vec<String>,
    /// What people wrote beside the text.
    pub comments: Vec<Comment>,
    /// The tracked changes nobody accepted or rejected yet, whichever way the text was taken.
    pub changes: Vec<Change>,
    /// The pictures, in their order.
    pub images: Vec<Image>,
    /// Some text is hidden: it is not in `blocks`.
    pub hidden: bool,
}

/// A piece of a document.
#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    /// A paragraph, of whatever sort.
    Paragraph(Paragraph),
    /// A table.
    Table(Table),
    /// A slide of a presentation begins here.
    Slide {
        /// Its number, from 1.
        number: u32,
        /// It is not shown.
        hidden: bool,
    },
    /// What the speaker of the slide has written down for himself.
    Speaker(Vec<Paragraph>),
}

/// What a paragraph is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Role {
    /// Text.
    #[default]
    Text,
    /// The title of the document.
    Title,
    /// A heading, from 1 for the highest to 9.
    Heading(u8),
    /// An item of a list, and how deep in it, from 0.
    Item(u8),
    /// A line of a table of contents. It is not in what [`Document::text`] and [`Document::markdown`] give, as it says everything twice.
    Contents,
}

/// A paragraph.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Paragraph {
    /// What it is.
    pub role: Role,
    /// The number or sign in front of it as Word shows it: `2.1`, `(a)`, `•`. It is no part of `text`.
    pub label: String,
    /// Its text. A line break is a line feed.
    pub text: String,
    /// What is said of parts of the text, in the order they begin in.
    pub marks: Vec<Mark>,
}

/// A part of a text, from byte to byte.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    /// Where it begins.
    pub from: usize,
    /// Behind its last byte; the same as `from` for what stands between two letters.
    pub to: usize,
    /// What is said of it.
    pub what: Marked,
}

/// What is said of a part of a text.
#[derive(Clone, Debug, PartialEq)]
pub enum Marked {
    /// It is bold.
    Bold,
    /// It is italic.
    Italic,
    /// It is struck through, for good: a tracked deletion is a [`Change`].
    Struck,
    /// It leads to an address, or with `#` to a place in the document.
    Link(String),
    /// Here a note is referred to, by its place in [`Document::notes`].
    Note(usize),
    /// Here is a picture, by its place in [`Document::images`].
    Image(usize),
}

/// A table.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Table {
    /// Its rows.
    pub rows: Vec<TableRow>,
}

/// A row of a table.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TableRow {
    /// It is repeated at the top of each page.
    pub header: bool,
    /// Its cells. Those that a cell above reaches into are not there.
    pub cells: Vec<TableCell>,
}

/// A cell of a table.
#[derive(Clone, Debug, PartialEq)]
pub struct TableCell {
    /// The column it begins in, from 0.
    pub column: usize,
    /// How many columns it covers.
    pub columns: usize,
    /// How many rows it covers.
    pub rows: usize,
    /// What is in it; there may be tables in it too.
    pub blocks: Vec<Block>,
}

/// What somebody wrote beside the text.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Comment {
    /// Who.
    pub author: String,
    /// When, by the clock of the author.
    pub at: Option<DateTime>,
    /// What.
    pub text: String,
    /// The text it is about; empty if it stands between two letters.
    pub about: String,
    /// The comment it answers, by its place in the list.
    pub answers: Option<usize>,
    /// It was marked as dealt with.
    pub done: bool,
}

/// Something that was put in or taken out while changes were tracked.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Change {
    /// Taken out; else put in. What was moved is both.
    pub deleted: bool,
    /// Who.
    pub author: String,
    /// When, by the clock of the author.
    pub at: Option<DateTime>,
    /// The text. Paragraphs are apart by line feeds.
    pub text: String,
}

/// A picture.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Image {
    /// What people wrote about it, or what it is called.
    pub name: String,
    /// What a file of it ends with: `png`, `emf`. Empty for one that is not in the file.
    pub extension: String,
    /// The file itself, if [`DocumentOptions::pictures`] asked for it.
    pub bytes: Option<Arc<[u8]>>,
}

impl Document {
    /// Reads a Word document or a PowerPoint presentation, with macros or without, or a template of either.
    pub fn read(file: &[u8], options: &DocumentOptions) -> Result<Self, Error> {
        let mut cursor = Cursor::new(file);
        let found = kind::of(&mut cursor)?;
        let word = matches!(found, Kind::Docx | Kind::Docm | Kind::Dotx | Kind::Dotm);
        let slides = matches!(
            found,
            Kind::Pptx | Kind::Pptm | Kind::Potx | Kind::Potm | Kind::Ppsx | Kind::Ppsm
        );
        if !word && !slides {
            return Err(Error::WrongKind(found));
        }
        let directory = Directory::read(&mut cursor, kind::PARTS)?;
        let mut parts = Parts {
            scan: Scan::new(Stream::new(cursor, options.unpacked), 1 << 20),
            directory,
            images: HashMap::new(),
            left: options.unpacked,
            unread: options.unpacked.saturating_mul(2),
        };
        let main = package::main_part(&mut parts.scan, &parts.directory)?;
        let main = main.ok_or_else(|| Error::damaged(""))?;
        let mut document = Self {
            kind: found,
            title: String::new(),
            creator: String::new(),
            created: None,
            changed: None,
            blocks: Vec::new(),
            headers: Vec::new(),
            footers: Vec::new(),
            notes: Vec::new(),
            comments: Vec::new(),
            changes: Vec::new(),
            images: Vec::new(),
            hidden: false,
        };
        document.properties(&mut parts)?;
        if word {
            word::read(&mut parts, &main, options, &mut document)?;
        } else {
            slides::read(&mut parts, &main, options, &mut document)?;
        }
        Ok(document)
    }

    fn properties(&mut self, parts: &mut Parts<'_>) -> Result<(), Error> {
        let relations = parts.relations("")?;
        let core = relations.first("core-properties");
        let Some(entry) = core.and_then(|part| parts.directory.find(part)) else {
            return Ok(());
        };
        parts.scan.open(entry, Whose::Office)?;
        let mut text = String::new();
        loop {
            match parts.scan.next()? {
                Token::Tag => {
                    let tag = parts.scan.tag();
                    let said = text.trim();
                    if tag.closes() && !said.is_empty() {
                        match tag.local() {
                            b"title" => said.clone_into(&mut self.title),
                            b"creator" => said.clone_into(&mut self.creator),
                            b"created" => self.created = moment(said),
                            b"modified" => self.changed = moment(said),
                            _ => {}
                        }
                    }
                    text.clear();
                }
                Token::Text => {
                    if !xml::unescape(parts.scan.bytes(), &mut text) {
                        return Err(parts.scan.stream.damaged());
                    }
                }
                Token::Raw => text.push_str(&String::from_utf8_lossy(parts.scan.bytes())),
                Token::End => return Ok(()),
            }
        }
    }

    /// All of it as plain text: each paragraph a line, with its number in front; the cells of a table apart by tabs; the notes at the end, by the numbers that stand in
    /// the text as `[1]`. Headers, footers and comments are left out.
    pub fn text(&self) -> String {
        show::text(self)
    }

    /// The same in Markdown, for people and language models: headings, lists, tables, links, bold and italic. Where a cell of a table covers several places, a short text
    /// stands in each of them, since Markdown has no such cells.
    pub fn markdown(&self) -> String {
        show::markdown(self)
    }
}

/// `2026-12-23T10:00:00Z`; the zone is left out.
fn moment(text: &str) -> Option<DateTime> {
    text.get(..19).unwrap_or(text).parse().ok()
}

/// The parts of the file.
struct Parts<'f> {
    scan: Scan<Cursor<&'f [u8]>>,
    directory: Directory,
    /// Pictures read before, by the name of their part.
    images: HashMap<String, Arc<[u8]>>,
    /// Bytes the document may still take: a few letters in a file can stand for many.
    left: u64,
    /// Bytes that may still be unpacked for it.
    unread: u64,
}

impl Parts<'_> {
    /// Counts what goes into the document. Each piece of it takes some memory besides its text.
    fn spend(&mut self, bytes: usize) -> Result<(), Error> {
        let left = self.left.checked_sub(bytes as u64 + 32);
        self.left = left.ok_or(Error::TooLarge(Limit::Unpacked))?;
        Ok(())
    }

    fn relations(&mut self, part: &str) -> Result<Relations, Error> {
        package::relations(&mut self.scan, &self.directory, part)
    }

    /// A part of XML as a whole; none where it is not there.
    fn read(&mut self, part: &str) -> Result<Option<Vec<u8>>, Error> {
        Ok(self.whole(part)?.map(xml::narrow))
    }

    fn whole(&mut self, part: &str) -> Result<Option<Vec<u8>>, Error> {
        let Some(entry) = self.directory.find(part) else {
            return Ok(None);
        };
        // A part may be named again and again.
        self.unread = self
            .unread
            .checked_sub(entry.size)
            .ok_or(Error::TooLarge(Limit::Unpacked))?;
        self.scan.stream.whole(entry, u64::MAX).map(Some)
    }

    /// The part a relation of this kind leads to.
    fn related(
        &mut self,
        relations: &Relations,
        kind: &str,
    ) -> Result<Option<(String, Vec<u8>)>, Error> {
        let Some(part) = relations.first(kind) else {
            return Ok(None);
        };
        let bytes = self.read(part)?;
        Ok(bytes.map(|b| (part.to_owned(), b)))
    }

    /// A picture by its relation.
    fn image(
        &mut self,
        relations: &Relations,
        id: &str,
        name: String,
        whole: bool,
    ) -> Result<Image, Error> {
        self.spend(name.len())?;
        let mut image = Image {
            name,
            ..Image::default()
        };
        let Some(part) = relations.part(id) else {
            return Ok(image);
        };
        let end = part.rsplit_once('.').map_or("", |(_, e)| e);
        image.extension = end.to_lowercase();
        if whole {
            let bytes = match self.images.get(part) {
                Some(bytes) => Some(bytes.clone()),
                None => self.whole(part)?.map(Into::into),
            };
            if let Some(bytes) = bytes {
                if let Some(look) = Look::of(&bytes) {
                    look.format.extension().clone_into(&mut image.extension);
                }
                self.images.insert(part.to_owned(), bytes.clone());
                image.bytes = Some(bytes);
            }
        }
        Ok(image)
    }
}
