//! PowerPoint presentations (ISO/IEC 29500-1 clause 19).

use super::letters::{bullet, count};
use super::walk::Walker;
use super::{
    Block, Document, DocumentOptions, Mark, Marked, Paragraph, Parts, Role, Table, TableCell,
    TableRow,
};
use crate::error::{Error, Limit};
use crate::package::Relation;
use crate::xml::Tag;

type Done = Result<(), Error>;

struct Making<'c, 'f> {
    parts: &'c mut Parts<'f>,
    relations: Vec<Relation>,
    pictures: bool,
    document: &'c mut Document,
}

/// What a shape is a place for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    Title,
    /// The points of a slide: a list without being said so.
    Points,
    /// Any other, and a shape that is no such place.
    Free,
    /// Numbers of slides and days.
    Edge,
}

fn related(tag: Tag<'_>, name: &[u8]) -> String {
    let with = [b"r:", name].concat();
    let mut found = tag.attributes().filter(|(n, _)| *n == with);
    let value = found.next().map(|(_, v)| v).unwrap_or_default();
    String::from_utf8_lossy(value).into_owned()
}

pub(super) fn read(
    parts: &mut Parts<'_>,
    main: &str,
    options: &DocumentOptions,
    document: &mut Document,
) -> Done {
    let relations = parts.relations(main)?;
    let bytes = parts.read(main)?.ok_or_else(|| Error::damaged(main))?;
    let mut slides = Vec::new();
    Walker::new(&bytes, main)?.each(&mut |x, tag| {
        if tag.local() != b"sldIdLst" {
            return Ok(());
        }
        x.each(&mut |_, tag| {
            let id = related(tag, b"id");
            let found = relations.iter().find(|r| r.id == id && !r.outside);
            slides.extend(found.map(|r| r.target.clone()));
            Ok(())
        })
    })?;
    let mut making = Making {
        parts,
        relations: Vec::new(),
        pictures: options.pictures,
        document,
    };
    for (n, part) in (1..).zip(slides) {
        let Some(bytes) = making.parts.read(&part)? else {
            return Err(Error::damaged(&part));
        };
        making.relations = making.parts.relations(&part)?;
        let mut hidden = false;
        let mut blocks = Vec::new();
        let mut walker = Walker::root(&bytes, &part, &mut |tag| hidden = !tag.yes(b"show", true))?;
        making.slide(&mut walker, &mut blocks)?;
        making
            .document
            .blocks
            .push(Block::Slide { number: n, hidden });
        // The title is read first, wherever it lies.
        let title = |b: &Block| matches!(b, Block::Paragraph(p) if p.role == Role::Heading(1));
        blocks.sort_by_key(|b| !title(b));
        making.document.blocks.append(&mut blocks);
        if let Some((part, bytes)) = making
            .parts
            .related(&making.relations.clone(), "notesSlide")?
        {
            making.relations = making.parts.relations(&part)?;
            making.slide(&mut Walker::new(&bytes, &part)?, &mut blocks)?;
            let said: Vec<Paragraph> = blocks
                .into_iter()
                .filter_map(|b| match b {
                    Block::Paragraph(p) if !p.text.trim().is_empty() => Some(Paragraph {
                        role: Role::Text,
                        label: String::new(),
                        ..p
                    }),
                    Block::Paragraph(_)
                    | Block::Table(_)
                    | Block::Slide { .. }
                    | Block::Speaker(_) => None,
                })
                .collect();
            if !said.is_empty() {
                making.document.blocks.push(Block::Speaker(said));
            }
        }
    }
    Ok(())
}

impl Making<'_, '_> {
    fn slide(&mut self, x: &mut Walker<'_>, out: &mut Vec<Block>) -> Done {
        x.each(&mut |x, tag| match tag.local() {
            b"cSld" => x.each(&mut |x, tag| match tag.local() {
                b"spTree" => self.shapes(x, out),
                _ => Ok(()),
            }),
            _ => Ok(()),
        })
    }

    fn shapes(&mut self, x: &mut Walker<'_>, out: &mut Vec<Block>) -> Done {
        x.each(&mut |x, tag| match tag.local() {
            b"grpSp" => self.shapes(x, out),
            b"AlternateContent" => super::word::choice(x, &mut |x| self.shapes(x, out)),
            b"sp" | b"cxnSp" | b"pic" | b"graphicFrame" => self.shape(x, out),
            _ => Ok(()),
        })
    }

    fn shape(&mut self, x: &mut Walker<'_>, out: &mut Vec<Block>) -> Done {
        let mut place = Place::Free;
        let mut name = String::new();
        x.each(&mut |x, tag| match tag.local() {
            b"nvSpPr" | b"nvPicPr" | b"nvGraphicFramePr" | b"nvCxnSpPr" => x.each(&mut |x, tag| {
                if tag.local() == b"cNvPr" {
                    let said = [&b"descr"[..], b"title", b"name"];
                    let mut said = said.iter().filter_map(|n| tag.text(n));
                    name = said.find(|t| !t.trim().is_empty()).unwrap_or_default();
                }
                x.each(&mut |_, tag| {
                    if tag.local() == b"ph" {
                        place = match tag.get(b"type") {
                            Some(b"title" | b"ctrTitle") => Place::Title,
                            Some(b"sldNum" | b"ftr" | b"dt" | b"hdr" | b"sldImg") => Place::Edge,
                            None | Some(b"body" | b"obj") => Place::Points,
                            Some(_) => Place::Free,
                        };
                    }
                    Ok(())
                })
            }),
            b"txBody" if place != Place::Edge => {
                let mut all = Vec::new();
                self.body(x, place, &mut all)?;
                if place == Place::Title {
                    // A title is one, however many lines it has.
                    let texts: Vec<&str> = all.iter().map(|p| p.text.trim()).collect();
                    let text = texts.join("\n").trim().to_owned();
                    if !text.is_empty() {
                        out.push(Block::Paragraph(Paragraph {
                            role: Role::Heading(1),
                            text,
                            ..Paragraph::default()
                        }));
                    }
                    return Ok(());
                }
                let some = all.into_iter().filter(|p| !p.text.trim().is_empty());
                out.extend(some.map(Block::Paragraph));
                Ok(())
            }
            b"blipFill" => x.each(&mut |_, tag| {
                if tag.local() == b"blip" {
                    let id = related(tag, b"embed");
                    let image =
                        self.parts
                            .image(&self.relations, &id, name.clone(), self.pictures)?;
                    self.image(image, out);
                }
                Ok(())
            }),
            b"graphic" => x.each(&mut |x, _| {
                x.each(&mut |x, tag| match tag.local() {
                    b"tbl" => {
                        let table = self.table(x)?;
                        out.push(Block::Table(table));
                        Ok(())
                    }
                    b"chart" => {
                        let image = super::Image {
                            name: std::mem::take(&mut name),
                            ..super::Image::default()
                        };
                        self.image(image, out);
                        Ok(())
                    }
                    b"relIds" => {
                        let id = related(tag, b"dm");
                        let found = self.relations.iter().find(|r| r.id == id && !r.outside);
                        if let Some(part) = found.map(|r| r.target.clone()) {
                            let words = self.parts.read(&part)?.unwrap_or_default();
                            if !words.is_empty() {
                                diagram(&words, &part, out)?;
                            }
                        }
                        Ok(())
                    }
                    _ => Ok(()),
                })
            }),
            _ => Ok(()),
        })
    }

    fn image(&mut self, image: super::Image, out: &mut Vec<Block>) {
        let n = self.document.images.len();
        self.document.images.push(image);
        out.push(Block::Paragraph(Paragraph {
            marks: vec![Mark {
                from: 0,
                to: 0,
                what: Marked::Image(n),
            }],
            ..Paragraph::default()
        }));
    }

    fn table(&mut self, x: &mut Walker<'_>) -> Result<Table, Error> {
        let mut table = Table::default();
        let mut header = false;
        x.each(&mut |x, tag| {
            if tag.local() == b"tblPr" {
                header = tag.yes(b"firstRow", false);
            }
            if tag.local() != b"tr" {
                return Ok(());
            }
            let mut row = TableRow {
                header: std::mem::take(&mut header),
                cells: Vec::new(),
            };
            let mut column = 0;
            x.each(&mut |x, tag| {
                if tag.local() != b"tc" {
                    return Ok(());
                }
                let at = column;
                column += 1;
                self.parts.spend(0)?;
                if column > 1000 {
                    return Err(Error::TooLarge(Limit::Columns));
                }
                // Covered by the one before or above.
                if tag.yes(b"hMerge", false) || tag.yes(b"vMerge", false) {
                    return Ok(());
                }
                let span = |name| tag.number(name).unwrap_or(1).clamp(1, 1000) as usize;
                let (columns, rows) = (span(b"gridSpan"), span(b"rowSpan"));
                let mut all = Vec::new();
                x.each(&mut |x, tag| match tag.local() {
                    b"txBody" => self.body(x, Place::Free, &mut all),
                    _ => Ok(()),
                })?;
                row.cells.push(TableCell {
                    column: at,
                    columns,
                    rows,
                    blocks: all.into_iter().map(Block::Paragraph).collect(),
                });
                Ok(())
            })?;
            table.rows.push(row);
            Ok(())
        })?;
        Ok(table)
    }

    /// The paragraphs of a shape.
    fn body(&mut self, x: &mut Walker<'_>, place: Place, out: &mut Vec<Paragraph>) -> Done {
        // How far each level has counted, and in which way.
        let mut counts: [(u32, String); 9] = std::array::from_fn(|_| (0, String::new()));
        x.each(&mut |x, tag| {
            if tag.local() != b"p" {
                return Ok(());
            }
            self.parts.spend(0)?;
            let mut paragraph = Paragraph::default();
            let mut level = 0;
            let mut sign = (place == Place::Points).then(|| "•".to_owned());
            let mut counted = None;
            let mut font = String::new();
            x.each(&mut |x, tag| {
                if tag.local() != b"pPr" {
                    return piece(x, tag, &self.relations, &mut paragraph);
                }
                level = tag.number(b"lvl").unwrap_or(0).min(8) as u8;
                x.each(&mut |_, tag| {
                    match tag.local() {
                        b"buFont" => font = tag.text(b"typeface").unwrap_or_default(),
                        b"buNone" => sign = None,
                        b"buChar" => {
                            let said = tag.text(b"char").unwrap_or_default();
                            sign = Some(said);
                        }
                        b"buAutoNum" => {
                            let start = tag.number(b"startAt").unwrap_or(1);
                            counted = Some((tag.text(b"type").unwrap_or_default(), start));
                        }
                        _ => {}
                    }
                    Ok(())
                })
            })?;
            let at = usize::from(level);
            let empty = paragraph.text.trim().is_empty();
            let counted_so = counted.is_some();
            if let Some((way, start)) = counted.filter(|_| !empty) {
                if let Some((n, before)) = counts.get_mut(at) {
                    *n = if *n > 0 && *before == way {
                        *n + 1
                    } else {
                        start
                    };
                    before.clone_from(&way);
                    sign = Some(numbered(*n, &way));
                }
            } else if let Some((n, _)) = counts.get_mut(at) {
                *n = 0;
            }
            for (n, _) in counts.iter_mut().skip(at + 1) {
                *n = 0;
            }
            if let Some(sign) = sign.filter(|s| !s.trim().is_empty() && !empty) {
                paragraph.role = Role::Item(level);
                paragraph.label = if counted_so {
                    sign
                } else {
                    bullet(&sign, &font)
                };
            }
            let links = paragraph.marks.iter().map(|m| match &m.what {
                Marked::Link(to) => to.len(),
                Marked::Bold
                | Marked::Italic
                | Marked::Struck
                | Marked::Note(_)
                | Marked::Image(_) => 0,
            });
            let size = paragraph.text.len() + links.sum::<usize>();
            self.parts.spend(size)?;
            out.push(paragraph);
            Ok(())
        })
    }
}

/// `arabicPeriod` is 1., `alphaLcParenBoth` is (a).
fn numbered(n: u32, way: &str) -> String {
    let format = if way.starts_with("alphaLc") {
        "lowerLetter"
    } else if way.starts_with("alphaUc") {
        "upperLetter"
    } else if way.starts_with("romanLc") {
        "lowerRoman"
    } else if way.starts_with("romanUc") {
        "upperRoman"
    } else if way.starts_with("circleNum") {
        "decimalEnclosedCircle"
    } else if way.starts_with("ea1") {
        "chineseCounting"
    } else {
        "decimal"
    };
    let number = count(n, format);
    if way.ends_with("ParenBoth") {
        format!("({number})")
    } else if way.ends_with("ParenR") {
        format!("{number})")
    } else if way.ends_with("Period") {
        format!("{number}.")
    } else {
        number
    }
}

/// What may stand in a paragraph of a drawing.
fn piece(x: &mut Walker<'_>, tag: Tag<'_>, relations: &[Relation], out: &mut Paragraph) -> Done {
    match tag.local() {
        b"r" | b"fld" => {
            let from = out.text.len();
            let mut said = Vec::new();
            x.each(&mut |x, tag| match tag.local() {
                b"rPr" => {
                    if tag.yes(b"b", false) {
                        said.push(Marked::Bold);
                    }
                    if tag.yes(b"i", false) {
                        said.push(Marked::Italic);
                    }
                    if tag.get(b"strike").is_some_and(|s| s != b"noStrike") {
                        said.push(Marked::Struck);
                    }
                    x.each(&mut |_, tag| {
                        if tag.local() == b"hlinkClick" {
                            let id = related(tag, b"id");
                            let found = relations.iter().find(|r| r.id == id && r.outside);
                            said.extend(found.map(|r| Marked::Link(r.target.clone())));
                        }
                        Ok(())
                    })
                }
                b"t" => {
                    let mut text = String::new();
                    x.text(&mut text)?;
                    out.text
                        .push_str(&text.replace('\u{B}', "\n").replace('\t', " "));
                    Ok(())
                }
                _ => Ok(()),
            })?;
            let to = out.text.len();
            for what in said.into_iter().filter(|_| to > from) {
                let before = out.marks.iter_mut().rev().take(4);
                let before = before.into_iter().find(|m| m.to == from && m.what == what);
                match before {
                    Some(before) => before.to = to,
                    None => out.marks.push(Mark { from, to, what }),
                }
            }
            Ok(())
        }
        b"br" => {
            out.text.push('\n');
            Ok(())
        }
        b"m" | b"oMath" | b"oMathPara" => super::word::math(x, &mut out.text),
        b"AlternateContent" => super::word::choice(x, &mut |x| {
            x.each(&mut |x, tag| piece(x, tag, relations, out))
        }),
        _ => Ok(()),
    }
}

/// The words of a drawing of boxes and arrows (SmartArt), one paragraph for each box.
pub(super) fn diagram(bytes: &[u8], part: &str, out: &mut Vec<Block>) -> Done {
    Walker::new(bytes, part)?.each(&mut |x, tag| {
        if tag.local() != b"ptLst" {
            return Ok(());
        }
        x.each(&mut |x, _| {
            x.each(&mut |x, tag| {
                if tag.local() != b"t" {
                    return Ok(());
                }
                x.each(&mut |x, tag| {
                    if tag.local() != b"p" {
                        return Ok(());
                    }
                    let mut paragraph = Paragraph::default();
                    x.each(&mut |x, tag| piece(x, tag, &[], &mut paragraph))?;
                    if !paragraph.text.trim().is_empty() {
                        paragraph.role = Role::Item(0);
                        paragraph.label = "•".to_owned();
                        out.push(Block::Paragraph(paragraph));
                    }
                    Ok(())
                })
            })
        })
    })
}
