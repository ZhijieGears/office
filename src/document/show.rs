//! A document written out as plain text and as Markdown.

use super::{Block, Document, Mark, Marked, Paragraph, Role, Table};

/// How long a text may be that stands in every place its cell covers.
const REPEATED: usize = 200;
/// Columns a cell is repeated in at most.
const WIDEST: usize = 64;
/// Bytes that may be written only to fill places: a table as people make them needs no more.
const SPARE: usize = 16 << 20;

pub(super) fn text(document: &Document) -> String {
    let mut out = String::new();
    blocks(&document.blocks, &mut out);
    for (n, note) in document.notes.iter().enumerate() {
        out.push_str(&format!("[{}] {note}\n", n + 1));
    }
    out
}

/// Blocks as plain text, each paragraph with a line feed behind.
pub(super) fn blocks(all: &[Block], out: &mut String) {
    for block in all {
        match block {
            Block::Paragraph(paragraph) => line(paragraph, out),
            Block::Table(table) => {
                for row in &table.rows {
                    let mut next = 0;
                    for cell in &row.cells {
                        // Each cell stands behind as many tabs as there are columns before it.
                        let tabs = cell.column.saturating_sub(next).min(WIDEST);
                        out.extend(std::iter::repeat_n('\t', tabs));
                        next = cell.column;
                        let mut inside = String::new();
                        blocks(&cell.blocks, &mut inside);
                        out.push_str(&flat(&inside, " "));
                    }
                    out.push('\n');
                }
            }
            Block::Slide { .. } => {
                if !out.is_empty() {
                    out.push('\n');
                }
            }
            Block::Speaker(paragraphs) => paragraphs.iter().for_each(|p| line(p, out)),
        }
    }
}

fn flat(text: &str, between: &str) -> String {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    lines.join(between).replace('\t', " ")
}

fn line(paragraph: &Paragraph, out: &mut String) {
    if paragraph.role == Role::Contents {
        return;
    }
    if let Role::Item(deep) = paragraph.role {
        out.extend(std::iter::repeat_n(' ', usize::from(deep) * 2));
    }
    if !paragraph.label.is_empty() {
        out.push_str(&paragraph.label);
        out.push(' ');
    }
    let mut from = 0;
    for mark in &paragraph.marks {
        if let Marked::Note(n) = mark.what {
            out.push_str(paragraph.text.get(from..mark.from).unwrap_or_default());
            out.push_str(&format!("[{}]", n + 1));
            from = mark.from;
        }
    }
    out.push_str(paragraph.text.get(from..).unwrap_or_default());
    out.push('\n');
}

pub(super) fn markdown(document: &Document) -> String {
    let mut out = String::new();
    each(&document.blocks, document, &mut SPARE.clone(), &mut out);
    for (n, note) in document.notes.iter().enumerate() {
        out.push_str(&format!("[^{}]: {}\n\n", n + 1, flat(note, " ")));
    }
    let end = out.trim_end().len();
    out.truncate(end);
    out.push('\n');
    out
}

fn each(all: &[Block], document: &Document, spare: &mut usize, out: &mut String) {
    let mut in_list = false;
    for block in all {
        let item = matches!(block, Block::Paragraph(p) if matches!(p.role, Role::Item(_)) && !p.text.trim().is_empty());
        if in_list && !item {
            out.push('\n');
        }
        match block {
            Block::Paragraph(paragraph) => {
                if paragraph.role == Role::Contents {
                    in_list = item;
                    continue;
                }
                let text = marked(paragraph, document);
                let text = text.trim();
                if text.is_empty() {
                    in_list = item;
                    continue;
                }
                let label = paragraph.label.as_str();
                let numbered = label.chars().any(char::is_alphanumeric);
                let label = if numbered {
                    format!("{label} ")
                } else {
                    String::new()
                };
                match paragraph.role {
                    Role::Title => out.push_str(&format!("# {}\n\n", flat(text, " "))),
                    Role::Heading(level) => {
                        let level = usize::from(level.clamp(1, 6));
                        out.push_str(&format!(
                            "{} {label}{}\n\n",
                            "#".repeat(level),
                            flat(text, " ")
                        ));
                    }
                    Role::Item(deep) => {
                        let pad = "  ".repeat(usize::from(deep));
                        let text = text.replace('\n', &format!("\n{pad}  "));
                        out.push_str(&format!("{pad}- {label}{text}\n"));
                    }
                    Role::Text | Role::Contents => {
                        // Two spaces at its end keep a line apart from the next.
                        let text = text.replace('\n', "  \n");
                        out.push_str(&format!("{label}{text}\n\n"));
                    }
                }
            }
            Block::Table(table) => grid(table, document, spare, out),
            Block::Slide { number, hidden } => {
                let hidden = if *hidden { ", hidden" } else { "" };
                out.push_str(&format!("---\n\n<!-- Slide {number}{hidden} -->\n\n"));
            }
            Block::Speaker(paragraphs) => {
                for paragraph in paragraphs {
                    let text = marked(paragraph, document);
                    if !text.trim().is_empty() {
                        out.push_str(&format!("> {}\n", flat(&text, " ")));
                    }
                }
                out.push('\n');
            }
        }
        in_list = item;
    }
    if in_list {
        out.push('\n');
    }
}

/// A text with what is said of its parts in the signs of Markdown.
fn marked(paragraph: &Paragraph, document: &Document) -> String {
    let text = paragraph.text.as_str();
    // Signs that open stand before those that close elsewhere, and what begins first ends last.
    let mut signs: Vec<(usize, u8, usize, String)> = Vec::new();
    for (n, mark) in paragraph.marks.iter().enumerate() {
        let Mark { from, to, what } = mark;
        let (mut from, mut to) = (*from, *to);
        let around = matches!(what, Marked::Bold | Marked::Italic | Marked::Struck);
        if around {
            // Bold may not begin or end with a space.
            let inside = text.get(from..to).unwrap_or_default();
            from += inside.len() - inside.trim_start().len();
            to = from + inside.trim().len();
            if from >= to || inside.contains('\n') {
                continue;
            }
        }
        // A heading is bold anyway.
        let heading = matches!(paragraph.role, Role::Heading(_) | Role::Title);
        let (open, close) = match what {
            Marked::Bold if heading => continue,
            Marked::Bold => ("**".to_owned(), "**".to_owned()),
            Marked::Italic => ("*".to_owned(), "*".to_owned()),
            Marked::Struck => ("~~".to_owned(), "~~".to_owned()),
            Marked::Link(_) if text.get(from..to).unwrap_or_default().trim().is_empty() => continue,
            Marked::Link(to) => {
                let to = to.replace(' ', "%20").replace(')', "%29");
                ("[".to_owned(), format!("]({to})"))
            }
            Marked::Note(n) => {
                signs.push((from, 1, n + 1, format!("[^{}]", n + 1)));
                continue;
            }
            Marked::Image(n) => {
                let image = document.images.get(*n);
                let name = image.map_or("", |i| i.name.as_str());
                let end = image.map_or("", |i| i.extension.as_str());
                let name = flat(name, " ").replace(['[', ']'], "");
                signs.push((from, 1, n + 1, format!("![{name}](image{}.{end})", n + 1)));
                continue;
            }
        };
        signs.push((from, 2, n, open));
        signs.push((to, 0, usize::MAX - n, close));
    }
    if signs.is_empty() {
        return text.to_owned();
    }
    signs.sort_by_key(|(at, order, n, _)| (*at, *order, *n));
    let mut out = String::with_capacity(text.len() + signs.len() * 4);
    let mut from = 0;
    for (at, _, _, sign) in signs {
        out.push_str(text.get(from..at).unwrap_or_default());
        out.push_str(&sign);
        from = at;
    }
    out.push_str(text.get(from..).unwrap_or_default());
    out
}

fn grid(table: &Table, document: &Document, spare: &mut usize, out: &mut String) {
    let width = table
        .rows
        .iter()
        .flat_map(|r| r.cells.iter().map(|c| c.column + c.columns.min(WIDEST)))
        .max()
        .unwrap_or(0);
    if width == 0 {
        return;
    }
    // By column: what a cell above still puts into the rows to come.
    let mut above: Vec<(usize, String)> = vec![(0, String::new()); width];
    for (n, row) in table.rows.iter().enumerate() {
        let mut line: Vec<String> = Vec::with_capacity(width);
        for (left, text) in &mut above {
            let there = *left > 0 && text.len() <= *spare;
            *spare -= if there { text.len() } else { 0 };
            line.push(if there { text.clone() } else { String::new() });
            *left = left.saturating_sub(1);
        }
        for cell in &row.cells {
            let mut inside = String::new();
            each(&cell.blocks, document, spare, &mut inside);
            let inside = flat(&inside, "<br>").replace('|', "\\|");
            let short = inside.len() <= REPEATED;
            if let Some(place) = line.get_mut(cell.column) {
                place.clone_from(&inside);
            }
            for column in cell.column..cell.column + cell.columns.min(WIDEST) {
                let again = short && column > cell.column && inside.len() <= *spare;
                if let Some(place) = line.get_mut(column).filter(|_| again) {
                    *spare -= inside.len();
                    place.clone_from(&inside);
                }
                if let Some(above) = above.get_mut(column) {
                    let text = if short && cell.rows > 1 {
                        inside.clone()
                    } else {
                        String::new()
                    };
                    *above = (cell.rows - 1, text);
                }
            }
        }
        // A row may be shorter than the first.
        let filled = line
            .iter()
            .rposition(|c| !c.is_empty())
            .map_or(1, |n| n + 1);
        let long = if n == 0 { width } else { filled.min(width) };
        let long = if *spare < long * 3 {
            filled.min(row.cells.len() + 1)
        } else {
            long
        };
        *spare = spare.saturating_sub(long * 3);
        let cells = line.get(..long).unwrap_or(&line);
        out.push_str(&format!("| {} |\n", cells.join(" | ")));
        if n == 0 {
            out.push_str(&format!("|{}\n", " --- |".repeat(width)));
        }
    }
    out.push('\n');
}
