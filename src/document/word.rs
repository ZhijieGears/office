//! Word documents (ISO/IEC 29500-1 clause 17).

use std::collections::{HashMap, HashSet};

use super::letters::{bullet, count, sign};
use super::walk::{Walker, on, value};
use super::{
    Block, Change, Comment, Document, DocumentOptions, Image, Mark, Marked, Paragraph, Parts, Role,
    Table, TableCell, TableRow, moment, show,
};
use crate::error::{Error, Limit};
use crate::package::Relation;
use crate::xml::Tag;

/// What a style says that matters here; what it does not say comes from the one it is based on.
#[derive(Clone, Debug, Default)]
struct Style {
    based: String,
    name: String,
    outline: Option<u8>,
    list: Option<String>,
    level: Option<u8>,
    bold: Option<bool>,
    italic: Option<bool>,
    struck: Option<bool>,
    hidden: Option<bool>,
}

/// A level of a list.
#[derive(Clone, Debug)]
struct Level {
    start: u32,
    format: String,
    text: String,
    font: String,
    /// The style whose paragraphs are at this level.
    style: String,
    /// Begins anew behind a paragraph of this level or a higher one, from 1; 0 for never.
    anew: Option<u8>,
    /// All numbers in it are digits.
    legal: bool,
}

impl Default for Level {
    fn default() -> Self {
        Self {
            start: 1,
            format: "decimal".to_owned(),
            text: String::new(),
            font: String::new(),
            style: String::new(),
            anew: None,
            legal: false,
        }
    }
}

#[derive(Clone, Debug, Default)]
struct List {
    levels: HashMap<u8, Level>,
    /// The style that has the levels instead.
    link: String,
}

/// What a paragraph refers to as its list: one of the lists, some of its levels said anew.
#[derive(Clone, Debug, Default)]
struct Use {
    list: String,
    starts: HashMap<u8, u32>,
    levels: HashMap<u8, Level>,
}

#[derive(Debug, Default)]
struct Lists {
    all: HashMap<String, List>,
    uses: HashMap<String, Use>,
    /// How far each list has counted, by level.
    counts: HashMap<String, [Option<u32>; 9]>,
    begun: HashSet<(String, u8)>,
}

/// How letters look.
#[derive(Clone, Copy, Debug, Default)]
struct Look {
    bold: bool,
    italic: bool,
    struck: bool,
    hidden: bool,
}

/// A field: `begin`, what is to be done, `separate`, what came of it, `end`.
#[derive(Debug, Default)]
struct Field {
    says: String,
    result: bool,
    from: usize,
    /// A box to be ticked, or what was picked from a list, for fields that have no result.
    shown: Option<String>,
}

/// Inserted or deleted, by the place of its change.
#[derive(Clone, Copy, Debug)]
struct Tracked {
    deleted: bool,
    change: usize,
}

struct Making<'c, 'f> {
    parts: &'c mut Parts<'f>,
    options: DocumentOptions,
    styles: HashMap<String, Style>,
    lists: Lists,
    relations: Vec<Relation>,
    /// Texts of the notes by whether they are at the end and their number, and their places once referred to.
    notes: HashMap<(bool, String), (String, Option<usize>)>,
    comments: HashMap<String, usize>,
    /// Comments whose text is being gone through.
    about: Vec<String>,
    fields: Vec<Field>,
    tracked: Vec<Tracked>,
    /// The last text belonged to the last change.
    flows: bool,
    /// The paragraph read last by the number other parts know it by.
    paragraph: String,
    document: &'c mut Document,
}

/// A paragraph while it is read.
#[derive(Default)]
struct Draft {
    text: String,
    marks: Vec<Mark>,
    /// What lies beside it: text boxes and drawings with words in them.
    beside: Vec<Block>,
}

type Done = Result<(), Error>;

pub(super) fn read(
    parts: &mut Parts<'_>,
    main: &str,
    options: &DocumentOptions,
    document: &mut Document,
) -> Done {
    let relations = parts.relations(main)?;
    let mut making = Making {
        parts,
        options: *options,
        styles: HashMap::new(),
        lists: Lists::default(),
        relations: Vec::new(),
        notes: HashMap::new(),
        comments: HashMap::new(),
        about: Vec::new(),
        fields: Vec::new(),
        tracked: Vec::new(),
        flows: false,
        paragraph: String::new(),
        document,
    };
    if let Some((part, bytes)) = making.parts.related(&relations, "styles")? {
        making.styles(&mut Walker::new(&bytes, &part)?)?;
    }
    if let Some((part, bytes)) = making.parts.related(&relations, "numbering")? {
        making.lists.read(&mut Walker::new(&bytes, &part)?)?;
    }
    for (kind, last) in [("footnotes", false), ("endnotes", true)] {
        if let Some((part, bytes)) = making.parts.related(&relations, kind)? {
            making.relations = making.parts.relations(&part)?;
            making.notes(&mut Walker::new(&bytes, &part)?, last)?;
        }
    }
    if let Some((part, bytes)) = making.parts.related(&relations, "comments")? {
        making.relations = making.parts.relations(&part)?;
        let ends = making.comments(&mut Walker::new(&bytes, &part)?)?;
        if let Some((part, bytes)) = making.parts.related(&relations, "commentsExtended")? {
            making.answers(&mut Walker::new(&bytes, &part)?, &ends)?;
        }
    }
    // Changes and pictures of the notes come behind; counting begins with the text itself.
    making.lists.counts.clear();
    making.lists.begun.clear();
    let bytes = making.parts.read(main)?;
    let bytes = bytes.ok_or_else(|| Error::damaged(main))?;
    making.relations = relations.clone();
    let mut walker = Walker::new(&bytes, main)?;
    let mut all = Vec::new();
    walker.each(&mut |x, tag| match tag.local() {
        b"body" => making.blocks(x, &mut all),
        _ => Ok(()),
    })?;
    making.document.blocks = all;
    for (kind, above) in [("header", true), ("footer", false)] {
        for relation in relations.iter().filter(|r| r.kind == kind && !r.outside) {
            let Some(bytes) = making.parts.read(&relation.target)? else {
                continue;
            };
            making.relations = making.parts.relations(&relation.target)?;
            let mut inside = Vec::new();
            making.fields.clear();
            making.blocks(&mut Walker::new(&bytes, &relation.target)?, &mut inside)?;
            let text = plain(&inside);
            let all = if above {
                &mut making.document.headers
            } else {
                &mut making.document.footers
            };
            if !text.is_empty() && !all.contains(&text) {
                all.push(text);
            }
        }
    }
    Ok(())
}

/// Blocks as text, without empty lines around.
fn plain(blocks: &[Block]) -> String {
    let mut text = String::new();
    show::blocks(blocks, &mut text);
    text.trim().to_owned()
}

/// The attribute with a relation, whatever its prefix: `r:id`, not `w:id`.
fn related(tag: Tag<'_>, name: &[u8]) -> Option<String> {
    let with = [b":", name].concat();
    let mut found = tag
        .attributes()
        .filter(|(n, _)| n.ends_with(&with) && !n.starts_with(b"w:"));
    let (_, value) = found.next()?;
    let mut out = String::new();
    crate::xml::unescape(value, &mut out).then_some(out)
}

fn small(tag: Tag<'_>) -> Option<u8> {
    tag.number(b"val").and_then(|n| u8::try_from(n).ok())
}

impl Making<'_, '_> {
    fn styles(&mut self, x: &mut Walker<'_>) -> Done {
        x.each(&mut |x, tag| {
            if tag.local() != b"style" {
                return Ok(());
            }
            let id = tag.text(b"styleId").unwrap_or_default();
            let mut style = Style::default();
            x.each(&mut |x, tag| {
                match tag.local() {
                    b"name" => style.name = value(tag).to_lowercase(),
                    b"basedOn" => style.based = value(tag),
                    b"pPr" => x.each(&mut |x, tag| {
                        match tag.local() {
                            b"outlineLvl" => style.outline = small(tag),
                            b"numPr" => {
                                (style.list, style.level) = numbered(x)?;
                            }
                            _ => {}
                        }
                        Ok(())
                    })?,
                    b"rPr" => x.each(&mut |_, tag| {
                        match tag.local() {
                            b"b" => style.bold = Some(on(tag)),
                            b"i" => style.italic = Some(on(tag)),
                            b"strike" | b"dstrike" => style.struck = Some(on(tag)),
                            b"vanish" => style.hidden = Some(on(tag)),
                            _ => {}
                        }
                        Ok(())
                    })?,
                    _ => {}
                }
                Ok(())
            })?;
            self.styles.insert(id, style);
            Ok(())
        })
    }

    fn notes(&mut self, x: &mut Walker<'_>, last: bool) -> Done {
        x.each(&mut |x, tag| {
            // The lines between the text and its notes are kept among them.
            let line = tag.get(b"type").is_some_and(|t| t != b"normal");
            if line || !matches!(tag.local(), b"footnote" | b"endnote") {
                return Ok(());
            }
            let id = tag.text(b"id").unwrap_or_default();
            let mut inside = Vec::new();
            self.blocks(x, &mut inside)?;
            self.notes.insert((last, id), (plain(&inside), None));
            Ok(())
        })
    }

    /// Reads the comments; gives the last paragraph of each, by which another part speaks of it.
    fn comments(&mut self, x: &mut Walker<'_>) -> Result<Vec<String>, Error> {
        let mut ends = Vec::new();
        x.each(&mut |x, tag| {
            if tag.local() != b"comment" {
                return Ok(());
            }
            let id = tag.text(b"id").unwrap_or_default();
            let mut comment = Comment {
                author: tag.text(b"author").unwrap_or_default(),
                at: tag.text(b"date").and_then(|d| moment(&d)),
                ..Comment::default()
            };
            let mut inside = Vec::new();
            self.paragraph.clear();
            self.blocks(x, &mut inside)?;
            comment.text = plain(&inside);
            ends.push(self.paragraph.clone());
            self.comments.insert(id, self.document.comments.len());
            self.document.comments.push(comment);
            Ok(())
        })?;
        Ok(ends)
    }

    fn answers(&mut self, x: &mut Walker<'_>, ends: &[String]) -> Done {
        let find = |id: Option<String>| {
            ends.iter()
                .position(|e| Some(e) == id.as_ref() && !e.is_empty())
        };
        x.each(&mut |_, tag| {
            let at = find(tag.text(b"paraId"));
            let answers = find(tag.text(b"paraIdParent"));
            if let Some(comment) = at.and_then(|at| self.document.comments.get_mut(at)) {
                comment.answers = answers;
                comment.done = tag.yes(b"done", false);
            }
            Ok(())
        })
    }

    /// All paragraphs and tables right inside an element.
    fn blocks(&mut self, x: &mut Walker<'_>, out: &mut Vec<Block>) -> Done {
        let mut held = None;
        self.more_blocks(x, out, &mut held)?;
        flush(&mut held, out);
        Ok(())
    }

    /// `held` is what stands in a paragraph whose end is not there: it goes on in the next.
    fn more_blocks(
        &mut self,
        x: &mut Walker<'_>,
        out: &mut Vec<Block>,
        held: &mut Option<Draft>,
    ) -> Done {
        x.each(&mut |x, tag| self.block(x, tag, out, held))
    }

    fn block(
        &mut self,
        x: &mut Walker<'_>,
        tag: Tag<'_>,
        out: &mut Vec<Block>,
        held: &mut Option<Draft>,
    ) -> Done {
        match tag.local() {
            b"p" => {
                self.paragraph = tag.text(b"paraId").unwrap_or_default();
                self.paragraph(x, out, held)
            }
            b"tbl" => {
                flush(held, out);
                let mut table = Table::default();
                let mut open = HashMap::new();
                self.rows(x, &mut table, &mut open)?;
                if !table.rows.is_empty() {
                    out.push(Block::Table(table));
                }
                Ok(())
            }
            b"ins" | b"moveTo" | b"del" | b"moveFrom" => {
                self.track(tag);
                let done = self.more_blocks(x, out, held);
                self.tracked.pop();
                done
            }
            b"sdt" => self.control(x, &mut |making, x| making.more_blocks(x, out, held)),
            b"customXml" | b"smartTag" | b"sdtContent" => self.more_blocks(x, out, held),
            b"AlternateContent" => choice(x, &mut |x| self.more_blocks(x, out, held)),
            _ => Ok(()),
        }
    }

    /// A content control: `f` for what is in it.
    fn control(
        &mut self,
        x: &mut Walker<'_>,
        f: &mut dyn FnMut(&mut Self, &mut Walker<'_>) -> Done,
    ) -> Done {
        x.each(&mut |x, tag| match tag.local() {
            b"sdtContent" => f(self, x),
            _ => Ok(()),
        })
    }

    fn track(&mut self, tag: Tag<'_>) {
        self.begin(change_of(tag));
    }

    fn begin(&mut self, change: Change) {
        // Word writes one change in many pieces.
        let deleted = change.deleted;
        let same =
            |c: &Change| (c.deleted, &c.author, c.at) == (deleted, &change.author, change.at);
        let changes = &mut self.document.changes;
        if !(self.flows && changes.last().is_some_and(same)) {
            changes.push(change);
        }
        let change = changes.len() - 1;
        self.tracked.push(Tracked { deleted, change });
        self.flows = true;
    }

    /// Whether what stands here is in the text as it was asked for.
    fn there(&self) -> bool {
        self.tracked
            .iter()
            .all(|t| t.deleted == self.options.original)
    }

    fn paragraph(
        &mut self,
        x: &mut Walker<'_>,
        out: &mut Vec<Block>,
        held: &mut Option<Draft>,
    ) -> Done {
        let mut draft = held.take().unwrap_or_default();
        self.parts.spend(0)?;
        let mut style = String::new();
        let mut outline = None;
        let (mut list, mut level) = (None, None);
        let mut ends: Option<Change> = None;
        for field in &mut self.fields {
            field.from = 0;
        }
        x.each(&mut |x, tag| {
            if tag.local() != b"pPr" {
                return self.inside(x, tag, &mut draft);
            }
            x.each(&mut |x, tag| {
                match tag.local() {
                    b"pStyle" => style = value(tag),
                    b"outlineLvl" => outline = small(tag),
                    b"numPr" => (list, level) = numbered(x)?,
                    b"rPr" => x.each(&mut |_, tag| {
                        if matches!(tag.local(), b"ins" | b"del" | b"moveFrom" | b"moveTo") {
                            ends = Some(change_of(tag));
                        }
                        Ok(())
                    })?,
                    _ => {}
                }
                Ok(())
            })
        })?;
        for n in 0..self.fields.len() {
            self.lead(n, &mut draft);
        }
        if let Some(ends) = ends {
            let deleted = ends.deleted;
            self.begin(ends);
            self.tracked.pop();
            if let Some(change) = self.document.changes.last_mut() {
                change.text.push('\n');
            }
            if deleted != self.options.original {
                out.append(&mut draft.beside);
                *held = Some(draft);
                return Ok(());
            }
        }
        if !self.there() {
            return Ok(());
        }
        for about in &mut self.about {
            about.push(' ');
        }
        let (role, label) = self.role(&style, outline, list, level, &draft.text);
        self.parts.spend(label.len())?;
        let end = draft.text.trim_end_matches('\n').len();
        draft.text.truncate(end);
        for mark in &mut draft.marks {
            mark.from = mark.from.min(end);
            mark.to = mark.to.min(end);
        }
        draft.marks.sort_by_key(|m| m.from);
        out.push(Block::Paragraph(Paragraph {
            role,
            label,
            text: draft.text,
            marks: draft.marks,
        }));
        out.append(&mut draft.beside);
        Ok(())
    }

    fn role(
        &mut self,
        style: &str,
        outline: Option<u8>,
        list: Option<String>,
        level: Option<u8>,
        text: &str,
    ) -> (Role, String) {
        let name = |s: &Style, begin: &str| {
            let rest = s.name.strip_prefix(begin)?.trim();
            rest.parse::<u8>().ok().filter(|n| (1..=9).contains(n))
        };
        let contents = of_style(&self.styles, style, |_, s| name(s, "toc"));
        let title = of_style(&self.styles, style, |_, s| {
            (s.name == "title").then_some(())
        });
        let outline = outline.or_else(|| {
            of_style(&self.styles, style, |_, s| {
                s.outline.or_else(|| name(s, "heading").map(|n| n - 1))
            })
        });
        let heading = outline.filter(|o| *o < 9).map(|o| o + 1);
        let own = |id: &str, s: &Style| Some((s.list.clone()?, s.level, id.to_owned()));
        let list = match list {
            Some(list) => Some((list, level, style.to_owned())),
            None => of_style(&self.styles, style, own),
        };
        let label = list
            .filter(|(id, ..)| id != "0")
            .and_then(|(id, level, style)| {
                let link = |s: &str| of_style(&self.styles, s, |_, s| s.list.clone());
                self.lists.next(&id, level, &style, &link)
            });
        let (label, level) = label.unwrap_or_default();
        let role = if contents.is_some() {
            Role::Contents
        } else if title.is_some() {
            Role::Title
        } else if let Some(level) = heading.filter(|_| !text.trim().is_empty()) {
            Role::Heading(level)
        } else if label.is_empty() {
            Role::Text
        } else {
            Role::Item(level)
        };
        (role, label)
    }

    /// What may stand in a paragraph beside its properties.
    fn inside(&mut self, x: &mut Walker<'_>, tag: Tag<'_>, draft: &mut Draft) -> Done {
        match tag.local() {
            b"r" => self.run(x, draft),
            b"hyperlink" => {
                let from = draft.text.len();
                let outside = related(tag, b"id").and_then(|id| {
                    let found = self.relations.iter().find(|r| r.id == id);
                    found.map(|r| r.target.clone())
                });
                let anchor = tag.text(b"anchor").map(|a| format!("#{a}"));
                x.each(&mut |x, tag| self.inside(x, tag, draft))?;
                let to = match (outside, anchor) {
                    (Some(to), Some(anchor)) if !to.contains('#') => Some(to + &anchor),
                    (to, anchor) => to.or(anchor),
                };
                if let Some(to) = to {
                    self.parts.spend(to.len())?;
                    draft.mark(from, Marked::Link(to));
                }
                Ok(())
            }
            b"ins" | b"moveTo" | b"del" | b"moveFrom" => {
                self.track(tag);
                let done = x.each(&mut |x, tag| self.inside(x, tag, draft));
                self.tracked.pop();
                done
            }
            b"sdt" => self.control(x, &mut |making, x| {
                x.each(&mut |x, tag| making.inside(x, tag, draft))
            }),
            b"fldSimple" => {
                self.fields.push(Field {
                    says: tag.text(b"instr").unwrap_or_default(),
                    result: true,
                    from: draft.text.len(),
                    shown: None,
                });
                x.each(&mut |x, tag| self.inside(x, tag, draft))?;
                self.lead(self.fields.len() - 1, draft);
                self.fields.pop();
                Ok(())
            }
            b"smartTag" | b"customXml" | b"sdtContent" | b"dir" | b"bdo" => {
                x.each(&mut |x, tag| self.inside(x, tag, draft))
            }
            b"commentRangeStart" => {
                let id = tag.text(b"id").unwrap_or_default();
                // Only comments that are there; what they are about is kept with their number in front.
                if self.comments.contains_key(&id) && self.about.len() < 100 {
                    self.about.push(format!("{id}\0"));
                }
                Ok(())
            }
            b"commentRangeEnd" => {
                let id = format!("{}\0", tag.text(b"id").unwrap_or_default());
                let at = self.about.iter().position(|a| a.starts_with(&id));
                if let Some(about) = at.map(|at| self.about.remove(at)) {
                    let at = self.comments.get(id.trim_end_matches('\0'));
                    let comment = at.and_then(|at| self.document.comments.get_mut(*at));
                    if let (Some(comment), Some(text)) = (comment, about.get(id.len()..)) {
                        text.trim().clone_into(&mut comment.about);
                    }
                }
                Ok(())
            }
            b"oMath" | b"oMathPara" => {
                let mut text = String::new();
                math(x, &mut text)?;
                self.push(draft, &text, Look::default())
            }
            b"AlternateContent" => {
                choice(x, &mut |x| x.each(&mut |x, tag| self.inside(x, tag, draft)))
            }
            _ => Ok(()),
        }
    }

    fn run(&mut self, x: &mut Walker<'_>, draft: &mut Draft) -> Done {
        let mut look = Look::default();
        x.each(&mut |x, tag| {
            if tag.local() == b"rPr" {
                return x.each(&mut |_, tag| {
                    match tag.local() {
                        b"rStyle" => {
                            let id = value(tag);
                            let says = |f: fn(&Style) -> Option<bool>| {
                                of_style(&self.styles, &id, |_, s| f(s)).unwrap_or(false)
                            };
                            look = Look {
                                bold: says(|s| s.bold),
                                italic: says(|s| s.italic),
                                struck: says(|s| s.struck),
                                hidden: says(|s| s.hidden),
                            };
                        }
                        b"b" => look.bold = on(tag),
                        b"i" => look.italic = on(tag),
                        b"strike" | b"dstrike" => look.struck = on(tag),
                        b"vanish" => look.hidden = on(tag),
                        _ => {}
                    }
                    Ok(())
                });
            }
            self.piece(x, tag, draft, look)
        })
    }

    /// A piece of a run.
    fn piece(&mut self, x: &mut Walker<'_>, tag: Tag<'_>, draft: &mut Draft, look: Look) -> Done {
        match tag.local() {
            b"t" | b"delText" => {
                let mut text = String::new();
                x.text(&mut text)?;
                // Space at the ends counts only where it is said to.
                if tag.get(b"space") != Some(b"preserve") {
                    let ends = |c: char| c.is_ascii_whitespace();
                    text = text.trim_matches(ends).to_owned();
                }
                // Line ends in the file are nothing but space, and hyphens that show only at the end of a line nothing.
                if text.contains(['\n', '\u{AD}', '\t']) {
                    text = text.replace(['\n', '\t'], " ").replace('\u{AD}', "");
                }
                self.push(draft, &text, look)?;
            }
            b"tab" | b"ptab" => self.push(draft, "\t", look)?,
            b"br" => {
                let page = matches!(tag.get(b"type"), Some(b"page" | b"column"));
                if !page || !draft.text.is_empty() {
                    self.push(draft, "\n", look)?;
                }
            }
            b"cr" => self.push(draft, "\n", look)?,
            b"noBreakHyphen" => self.push(draft, "\u{2011}", look)?,
            b"sym" => {
                let font = tag.text(b"font").unwrap_or_default();
                let code = tag.text(b"char").unwrap_or_default();
                let c = u32::from_str_radix(&code, 16).ok().and_then(char::from_u32);
                let c = c.map_or('\u{FFFD}', |c| {
                    let own = ('\u{E000}'..='\u{F8FF}').contains(&c);
                    sign(c, &font).unwrap_or(if own { '\u{FFFD}' } else { c })
                });
                self.push(draft, c.encode_utf8(&mut [0; 4]), look)?;
            }
            b"footnoteReference" | b"endnoteReference" => {
                let last = tag.local() == b"endnoteReference";
                let id = tag.text(b"id").unwrap_or_default();
                if self.there()
                    && let Some((text, place)) = self.notes.get_mut(&(last, id))
                {
                    let place = *place.get_or_insert_with(|| {
                        self.document.notes.push(std::mem::take(text));
                        self.document.notes.len() - 1
                    });
                    draft.mark(draft.text.len(), Marked::Note(place));
                }
            }
            b"fldChar" => self.field(x, tag, draft, look)?,
            b"instrText" => {
                if let Some(field) = self.fields.last_mut().filter(|f| !f.result) {
                    x.text(&mut field.says)?;
                }
            }
            b"ruby" => x.each(&mut |x, tag| match tag.local() {
                // How it is read stands above it.
                b"rubyBase" => x.each(&mut |x, tag| self.inside(x, tag, draft)),
                _ => Ok(()),
            })?,
            b"drawing" | b"pict" | b"object" => self.drawing(x, draft)?,
            b"AlternateContent" => choice(x, &mut |x| {
                x.each(&mut |x, tag| self.piece(x, tag, draft, look))
            })?,
            _ => {}
        }
        Ok(())
    }

    fn field(&mut self, x: &mut Walker<'_>, tag: Tag<'_>, draft: &mut Draft, look: Look) -> Done {
        match tag.get(b"fldCharType") {
            Some(b"begin") => {
                let mut field = Field::default();
                let (mut ticked, mut usual, mut picked) = (None, false, 0);
                let mut entries = Vec::new();
                x.each(&mut |x, tag| {
                    if tag.local() != b"ffData" {
                        return Ok(());
                    }
                    x.each(&mut |x, tag| {
                        x.each(&mut |_, tag| {
                            match tag.local() {
                                b"default" => {
                                    usual = on(tag);
                                    picked = tag.number(b"val").unwrap_or(picked);
                                }
                                b"checked" => ticked = Some(on(tag)),
                                b"result" => picked = tag.number(b"val").unwrap_or(0),
                                b"listEntry" => entries.push(value(tag)),
                                _ => {}
                            }
                            Ok(())
                        })?;
                        if tag.local() == b"checkBox" {
                            let yes = ticked.unwrap_or(usual);
                            field.shown = Some(if yes { "☒" } else { "☐" }.to_owned());
                        } else if tag.local() == b"ddList" {
                            field.shown = entries.get(picked as usize).cloned();
                        }
                        Ok(())
                    })
                })?;
                self.fields.push(field);
                if self.fields.len() > 100 {
                    return Err(Error::TooLarge(Limit::Depth));
                }
            }
            Some(b"separate") => {
                if let Some(field) = self.fields.last_mut() {
                    field.result = true;
                    field.from = draft.text.len();
                }
            }
            Some(b"end") => {
                if let Some(n) = self.fields.len().checked_sub(1) {
                    self.lead(n, draft);
                }
                if let Some(field) = self.fields.pop() {
                    let empty = !field.result || draft.text.len() <= field.from;
                    if let Some(shown) = field.shown.filter(|_| empty) {
                        self.push(draft, &shown, look)?;
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Marks the result of a field as a link, if it is one, as far as it goes in this paragraph.
    fn lead(&mut self, n: usize, draft: &mut Draft) {
        let Some(field) = self.fields.get(n).filter(|f| f.result) else {
            return;
        };
        let says = field.says.trim();
        let word = says
            .get(..9)
            .filter(|w| w.eq_ignore_ascii_case("HYPERLINK"));
        if word.is_none() || draft.text.len() <= field.from {
            return;
        }
        let rest = says.get(9..).unwrap_or_default();
        let mut quoted = rest.split('"');
        let before = quoted.next().unwrap_or_default();
        let first = quoted.next().unwrap_or_default().to_owned();
        let place = |s: &str| s.trim_end().ends_with("\\l");
        let second = if place(before) {
            None
        } else {
            let between = quoted.next().unwrap_or_default();
            quoted.next().filter(|_| place(between))
        };
        let to = match second {
            Some(second) => format!("{first}#{second}"),
            None if place(before) => format!("#{first}"),
            None => first,
        };
        draft.mark(field.from, Marked::Link(to));
    }

    /// Puts text into a paragraph, if it is part of the text as it was asked for, and into the changes and comments it belongs to.
    fn push(&mut self, draft: &mut Draft, text: &str, look: Look) -> Done {
        if text.is_empty() || self.fields.iter().any(|f| !f.result) {
            return Ok(());
        }
        // It is copied to all it belongs to.
        self.parts.spend(text.len() * (1 + self.about.len()))?;
        if let Some(tracked) = self.tracked.last() {
            if let Some(change) = self.document.changes.get_mut(tracked.change) {
                change.text.push_str(text);
            }
        } else {
            self.flows = false;
        }
        if !self.there() {
            return Ok(());
        }
        if look.hidden {
            self.document.hidden = true;
            return Ok(());
        }
        for about in &mut self.about {
            about.push_str(text);
        }
        let from = draft.text.len();
        draft.text.push_str(text);
        for (yes, what) in [
            (look.bold, Marked::Bold),
            (look.italic, Marked::Italic),
            (look.struck, Marked::Struck),
        ] {
            if yes {
                draft.mark(from, what);
            }
        }
        Ok(())
    }

    /// Pictures and what is written in shapes.
    fn drawing(&mut self, x: &mut Walker<'_>, draft: &mut Draft) -> Done {
        let mut name = String::new();
        self.shapes(x, draft, &mut name)
    }

    fn shapes(&mut self, x: &mut Walker<'_>, draft: &mut Draft, name: &mut String) -> Done {
        x.each(&mut |x, tag| {
            match tag.local() {
                b"docPr" | b"shape" => {
                    let said = [&b"descr"[..], b"alt", b"title", b"name"]
                        .iter()
                        .filter_map(|n| tag.text(n))
                        .find(|t| !t.trim().is_empty());
                    *name = said.unwrap_or_default();
                }
                b"blip" | b"imagedata" => {
                    let id = related(tag, b"embed").or_else(|| related(tag, b"id"));
                    if self.there() {
                        let whole = self.options.pictures;
                        let id = id.unwrap_or_default();
                        let image = self
                            .parts
                            .image(&self.relations, &id, name.clone(), whole)?;
                        self.image(draft, image);
                    }
                }
                b"chart" if self.there() => {
                    let image = Image {
                        name: std::mem::take(name),
                        ..Image::default()
                    };
                    self.image(draft, image);
                }
                b"relIds" => {
                    // A drawing of boxes and arrows, whose words are kept in a part of their own.
                    let id = related(tag, b"dm").unwrap_or_default();
                    let found = self.relations.iter().find(|r| r.id == id && !r.outside);
                    if let Some(part) = found.map(|r| r.target.clone()).filter(|_| self.there()) {
                        let words = self.parts.read(&part)?.unwrap_or_default();
                        if !words.is_empty() {
                            super::slides::diagram(&words, &part, &mut draft.beside)?;
                        }
                    }
                }
                b"txbxContent" => {
                    // A box has a life of its own: no field or list of the text around goes on in it.
                    let fields = std::mem::take(&mut self.fields);
                    let mut inside = Vec::new();
                    self.blocks(x, &mut inside)?;
                    self.fields = fields;
                    let empty = |b: &Block| matches!(b, Block::Paragraph(p) if p.text.is_empty());
                    draft
                        .beside
                        .extend(inside.into_iter().filter(|b| !empty(b)));
                    return Ok(());
                }
                b"AlternateContent" => return choice(x, &mut |x| self.shapes(x, draft, name)),
                _ => {}
            }
            self.shapes(x, draft, name)
        })
    }

    fn image(&mut self, draft: &mut Draft, image: Image) {
        let n = self.document.images.len();
        self.document.images.push(image);
        draft.mark(draft.text.len(), Marked::Image(n));
    }

    fn rows(
        &mut self,
        x: &mut Walker<'_>,
        table: &mut Table,
        open: &mut HashMap<usize, (usize, usize)>,
    ) -> Done {
        x.each(&mut |x, tag| match tag.local() {
            b"tr" => self.row(x, table, open),
            b"ins" | b"moveTo" | b"del" | b"moveFrom" => {
                self.track(tag);
                let done = self.rows(x, table, open);
                self.tracked.pop();
                done
            }
            b"sdt" => self.control(x, &mut |making, x| making.rows(x, table, open)),
            b"customXml" | b"sdtContent" => self.rows(x, table, open),
            _ => Ok(()),
        })
    }

    fn row(
        &mut self,
        x: &mut Walker<'_>,
        table: &mut Table,
        open: &mut HashMap<usize, (usize, usize)>,
    ) -> Done {
        self.parts.spend(0)?;
        let mut row = TableRow::default();
        let mut next = 0;
        let mut tracked = None;
        let number = table.rows.len();
        x.each(&mut |x, tag| {
            if tag.local() == b"trPr" {
                return x.each(&mut |_, tag| {
                    match tag.local() {
                        b"gridBefore" => {
                            next = span(tag) - usize::from(tag.number(b"val") == Some(0))
                        }
                        b"tblHeader" => row.header = on(tag),
                        b"ins" | b"del" => {
                            self.track(tag);
                            tracked = self.tracked.pop();
                        }
                        _ => {}
                    }
                    Ok(())
                });
            }
            self.tracked.extend(tracked);
            let done = self.cells(x, tag, table, &mut row, &mut next, open);
            if tracked.is_some() {
                self.tracked.pop();
            }
            done
        })?;
        let there = tracked.is_none_or(|t| t.deleted == self.options.original) && self.there();
        if there {
            table.rows.push(row);
        } else {
            open.retain(|_, (r, _)| *r < number);
        }
        Ok(())
    }

    fn cells(
        &mut self,
        x: &mut Walker<'_>,
        tag: Tag<'_>,
        table: &mut Table,
        row: &mut TableRow,
        next: &mut usize,
        open: &mut HashMap<usize, (usize, usize)>,
    ) -> Done {
        match tag.local() {
            b"tc" => {}
            b"sdt" => {
                return self.control(x, &mut |making, x| {
                    x.each(&mut |x, tag| making.cells(x, tag, table, row, next, open))
                });
            }
            b"customXml" => {
                return x.each(&mut |x, tag| self.cells(x, tag, table, row, next, open));
            }
            _ => return Ok(()),
        }
        let mut columns = 1;
        // Goes on from the cell above, or begins what the cells below go on from.
        let (mut goes_on, mut begins) = (false, false);
        let mut blocks = Vec::new();
        let mut held = None;
        // The properties stand in front of the blocks: both are gone through at once.
        x.each(&mut |x, tag| {
            if tag.local() == b"tcPr" {
                return x.each(&mut |_, tag| {
                    match tag.local() {
                        b"gridSpan" => columns = span(tag),
                        b"vMerge" => {
                            begins = tag.get(b"val") == Some(b"restart");
                            goes_on = !begins;
                        }
                        _ => {}
                    }
                    Ok(())
                });
            }
            self.block(x, tag, &mut blocks, &mut held)
        })?;
        flush(&mut held, &mut blocks);
        self.parts.spend(0)?;
        let column = *next;
        *next += columns;
        if *next > COLUMNS {
            return Err(Error::TooLarge(Limit::Columns));
        }
        if goes_on
            && let Some((r, c)) = open.get(&column)
            && let Some(above) = table.rows.get_mut(*r).and_then(|r| r.cells.get_mut(*c))
        {
            above.rows += 1;
            return Ok(());
        }
        open.remove(&column);
        if begins {
            open.insert(column, (table.rows.len(), row.cells.len()));
        }
        row.cells.push(TableCell {
            column,
            columns,
            rows: 1,
            blocks,
        });
        Ok(())
    }
}

/// The first thing a style or one it is based on says.
fn of_style<T>(
    styles: &HashMap<String, Style>,
    id: &str,
    says: impl Fn(&str, &Style) -> Option<T>,
) -> Option<T> {
    let mut id = id;
    for _ in 0..20 {
        let style = styles.get(id)?;
        if let Some(found) = says(id, style) {
            return Some(found);
        }
        id = &style.based;
    }
    None
}

fn change_of(tag: Tag<'_>) -> Change {
    Change {
        deleted: matches!(tag.local(), b"del" | b"moveFrom"),
        author: tag.text(b"author").unwrap_or_default(),
        at: tag.text(b"date").and_then(|d| moment(&d)),
        text: String::new(),
    }
}

/// Columns of a table: Word has at most 63.
const COLUMNS: usize = 1000;

/// How many columns something covers.
fn span(tag: Tag<'_>) -> usize {
    tag.number(b"val").unwrap_or(1).clamp(1, 1000) as usize
}

fn numbered(x: &mut Walker<'_>) -> Result<(Option<String>, Option<u8>), Error> {
    let (mut list, mut level) = (None, None);
    x.each(&mut |_, tag| {
        match tag.local() {
            b"numId" => list = Some(value(tag)),
            b"ilvl" => level = small(tag),
            _ => {}
        }
        Ok(())
    })?;
    Ok((list, level))
}

fn flush(held: &mut Option<Draft>, out: &mut Vec<Block>) {
    if let Some(mut draft) = held.take() {
        if !draft.text.is_empty() {
            out.push(Block::Paragraph(Paragraph {
                text: draft.text,
                marks: draft.marks,
                ..Paragraph::default()
            }));
        }
        out.append(&mut draft.beside);
    }
}

/// Of what is there for new programs and for old ones, the first.
pub(super) fn choice(x: &mut Walker<'_>, f: &mut dyn FnMut(&mut Walker<'_>) -> Done) -> Done {
    let mut taken = false;
    x.each(&mut |x, tag| {
        if matches!(tag.local(), b"Choice" | b"Fallback") && !std::mem::replace(&mut taken, true) {
            return f(x);
        }
        Ok(())
    })
}

/// A formula of mathematics in one line: `(a+b)/c`, `x^2`, `√(n)`.
pub(super) fn math(x: &mut Walker<'_>, out: &mut String) -> Done {
    x.each(&mut |x, tag| {
        let kind = tag.local();
        match kind {
            b"t" => return x.text(out),
            b"rPr" | b"ctrlPr" => return Ok(()),
            b"f" | b"sSup" | b"sSub" | b"sSubSup" | b"rad" | b"nary" | b"d" => {}
            _ => return math(x, out),
        }
        let mut pieces = Vec::new();
        let mut around = ('(', ')');
        let mut sum = '∫';
        x.each(&mut |x, tag| {
            if tag.local().ends_with(b"Pr") {
                return x.each(&mut |_, tag| {
                    let c = value(tag).chars().next();
                    match tag.local() {
                        b"begChr" => around.0 = c.unwrap_or(' '),
                        b"endChr" => around.1 = c.unwrap_or(' '),
                        b"chr" => sum = c.unwrap_or(sum),
                        _ => {}
                    }
                    Ok(())
                });
            }
            let mut text = String::new();
            math(x, &mut text)?;
            pieces.push((tag.local().to_vec(), text));
            Ok(())
        })?;
        let get = |name: &[u8]| {
            let found = pieces.iter().find(|(n, _)| n == name);
            found.map_or("", |(_, t)| t.as_str())
        };
        // More than one letter or number is kept together.
        let whole = |text: &str| {
            if text.chars().all(char::is_alphanumeric) {
                text.to_owned()
            } else {
                format!("({text})")
            }
        };
        let base = get(b"e");
        match kind {
            b"f" => out.push_str(&format!("{}/{}", whole(get(b"num")), whole(get(b"den")))),
            b"rad" => {
                let degree = get(b"deg");
                let degree = if degree.is_empty() {
                    String::new()
                } else {
                    format!("[{degree}]")
                };
                out.push_str(&format!("√{degree}({base})"));
            }
            b"d" => {
                let all: Vec<&str> = pieces
                    .iter()
                    .filter(|(n, _)| n == b"e")
                    .map(|(_, t)| t.as_str())
                    .collect();
                let inside = format!("{}{}{}", around.0, all.join(","), around.1);
                out.push_str(inside.trim());
            }
            _ => {
                if kind == b"nary" {
                    out.push(sum);
                } else {
                    out.push_str(&whole(base));
                }
                for (name, sign) in [(&b"sub"[..], '_'), (b"sup", '^')] {
                    let text = get(name);
                    if !text.is_empty() {
                        out.push(sign);
                        out.push_str(&whole(text));
                    }
                }
                if kind == b"nary" {
                    out.push(' ');
                    out.push_str(base);
                }
            }
        }
        Ok(())
    })
}

impl Draft {
    /// Says something of the text from here to its end; goes on where the same was said of what stands before.
    fn mark(&mut self, from: usize, what: Marked) {
        let to = self.text.len();
        let point = matches!(what, Marked::Note(_) | Marked::Image(_));
        if from >= to && !point {
            return;
        }
        let before = self
            .marks
            .iter_mut()
            .rev()
            .take(6)
            .find(|m| m.to == from && m.what == what && !point);
        if let Some(before) = before {
            before.to = to;
        } else {
            self.marks.push(Mark { from, to, what });
        }
    }
}

impl Lists {
    fn read(&mut self, x: &mut Walker<'_>) -> Done {
        x.each(&mut |x, tag| {
            match tag.local() {
                b"abstractNum" => {
                    let id = tag.text(b"abstractNumId").unwrap_or_default();
                    let mut list = List::default();
                    x.each(&mut |x, tag| {
                        match tag.local() {
                            b"lvl" => {
                                let at = tag.number(b"ilvl").unwrap_or(0) as u8;
                                list.levels.insert(at, level(x)?);
                            }
                            b"numStyleLink" => list.link = value(tag),
                            _ => {}
                        }
                        Ok(())
                    })?;
                    self.all.insert(id, list);
                }
                b"num" => {
                    let id = tag.text(b"numId").unwrap_or_default();
                    let mut used = Use::default();
                    x.each(&mut |x, tag| {
                        match tag.local() {
                            b"abstractNumId" => used.list = value(tag),
                            b"lvlOverride" => {
                                let at = tag.number(b"ilvl").unwrap_or(0) as u8;
                                x.each(&mut |x, tag| {
                                    match tag.local() {
                                        b"startOverride" => {
                                            used.starts.insert(at, tag.number(b"val").unwrap_or(1));
                                        }
                                        b"lvl" => {
                                            used.levels.insert(at, level(x)?);
                                        }
                                        _ => {}
                                    }
                                    Ok(())
                                })?;
                            }
                            _ => {}
                        }
                        Ok(())
                    })?;
                    self.uses.insert(id, used);
                }
                _ => {}
            }
            Ok(())
        })
    }

    /// Counts a paragraph and gives what stands in front of it, and its level.
    fn next(
        &mut self,
        id: &str,
        level: Option<u8>,
        style: &str,
        link: &dyn Fn(&str) -> Option<String>,
    ) -> Option<(String, u8)> {
        let mut used = self.uses.get(id)?;
        let mut list = self.all.get(&used.list)?;
        if !list.link.is_empty() && list.levels.is_empty() {
            used = self.uses.get(&link(&list.link)?)?;
            list = self.all.get(&used.list)?;
        }
        let find = |n: u8| used.levels.get(&n).or_else(|| list.levels.get(&n));
        let own =
            || (0..9).find(|n| find(*n).is_some_and(|l| l.style == style && !style.is_empty()));
        let level = level.or_else(own).unwrap_or(0).min(8);
        let at = usize::from(level);
        let counts = self.counts.entry(used.list.clone()).or_default();
        let start = |n: u8| {
            used.starts
                .get(&n)
                .copied()
                .or_else(|| find(n).map(|l| l.start))
        };
        // Said anew where to start: only the first time.
        let anew = used.starts.contains_key(&level) && self.begun.insert((id.to_owned(), level));
        for (n, count) in counts.iter_mut().enumerate() {
            if n < at {
                // Levels above that nobody used are taken as begun.
                count.get_or_insert_with(|| start(n as u8).unwrap_or(1));
            } else if n == at {
                *count = Some(match count {
                    Some(before) if !anew => before.saturating_add(1),
                    _ => start(level).unwrap_or(1),
                });
            } else {
                let stays = find(n as u8).and_then(|l| l.anew);
                if stays.is_none_or(|s| s != 0 && level < s) {
                    *count = None;
                }
            }
        }
        let found = find(level)?;
        if found.format == "bullet" {
            let sign = bullet(&found.text, &found.font);
            return Some((sign, level));
        }
        let mut label = String::new();
        let mut rest = found.text.chars().peekable();
        while let Some(c) = rest.next() {
            let of = rest
                .peek()
                .and_then(|n| n.to_digit(10))
                .filter(|n| (1..=9).contains(n));
            match of.filter(|_| c == '%') {
                Some(n) => {
                    rest.next();
                    let n = n as u8 - 1;
                    let format = find(n).map_or("decimal", |l| l.format.as_str());
                    let format = if found.legal { "decimal" } else { format };
                    let number = counts.get(usize::from(n)).copied().flatten();
                    label.push_str(&count(number.unwrap_or(1), format));
                }
                None => label.push(c),
            }
        }
        Some((label.trim().to_owned(), level))
    }
}

fn level(x: &mut Walker<'_>) -> Result<Level, Error> {
    let mut level = Level::default();
    x.each(&mut |x, tag| {
        match tag.local() {
            b"start" => level.start = tag.number(b"val").unwrap_or(1),
            b"numFmt" => level.format = value(tag),
            // Word takes no more.
            b"lvlText" => level.text = value(tag).chars().take(255).collect(),
            b"pStyle" => level.style = value(tag),
            b"lvlRestart" => level.anew = small(tag),
            b"isLgl" => level.legal = on(tag),
            b"rPr" => x.each(&mut |_, tag| {
                if tag.local() == b"rFonts" {
                    level.font = tag.text(b"ascii").unwrap_or_default();
                }
                Ok(())
            })?,
            _ => {}
        }
        Ok(())
    })?;
    Ok(level)
}
