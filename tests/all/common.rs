use std::io::Cursor;

use office::{Cell, Error, ReadOptions, Reader};

/// An archive of parts that are not packed.
pub fn zip(parts: &[(&str, &[u8])]) -> Vec<u8> {
    let (mut out, mut directory) = (Vec::new(), Vec::new());
    for (name, bytes) in parts {
        let at = out.len() as u32;
        let mut common = Vec::new();
        common.extend(20_u16.to_le_bytes());
        common.extend([0; 8]);
        common.extend(crc32fast::hash(bytes).to_le_bytes());
        common.extend((bytes.len() as u32).to_le_bytes());
        common.extend((bytes.len() as u32).to_le_bytes());
        common.extend((name.len() as u16).to_le_bytes());
        common.extend([0; 2]);
        out.extend(b"PK\x03\x04");
        out.extend(&common);
        out.extend(name.as_bytes());
        out.extend(*bytes);
        directory.extend(b"PK\x01\x02\x14\x00");
        directory.extend(&common);
        directory.extend([0; 10]);
        directory.extend(at.to_le_bytes());
        directory.extend(name.as_bytes());
    }
    let at = out.len() as u32;
    let count = (parts.len() as u16).to_le_bytes();
    out.extend(&directory);
    out.extend(b"PK\x05\x06\0\0\0\0");
    out.extend(count);
    out.extend(count);
    out.extend((directory.len() as u32).to_le_bytes());
    out.extend(at.to_le_bytes());
    out.extend([0; 2]);
    out
}

pub const TYPES: &str = r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/></Types>"#;
pub const ROOT: &str = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="r" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#;
const BOOK: &str = r#"<x:workbook xmlns:x="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:q="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><x:sheets><x:sheet name="S" sheetId="1" q:id="a"/></x:sheets></x:workbook>"#;
const RELATIONS: &str = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="a" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="/xl/s.xml"/><Relationship Id="b" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings" Target="t.xml"/></Relationships>"#;

/// A workbook of one sheet, by what is in its `sheetData` and in its shared strings.
pub fn book(rows: &str, texts: &str) -> Vec<u8> {
    let sheet = format!(
        "<worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><sheetData>{rows}</sheetData></worksheet>"
    );
    let texts = format!("<sst>{texts}</sst>");
    parts(sheet.as_bytes(), texts.as_bytes())
}

/// The same by all that is in the sheet.
pub fn sheet(inside: &str) -> Vec<u8> {
    let sheet = format!("<worksheet>{inside}</worksheet>");
    parts(sheet.as_bytes(), b"<sst/>")
}

/// A workbook by the bytes of its sheet and of its shared strings.
pub fn parts(sheet: &[u8], texts: &[u8]) -> Vec<u8> {
    zip(&[
        ("[Content_Types].xml", TYPES.as_bytes()),
        ("_rels/.rels", ROOT.as_bytes()),
        ("xl/workbook.xml", BOOK.as_bytes()),
        ("xl/_rels/workbook.xml.rels", RELATIONS.as_bytes()),
        ("xl/s.xml", sheet),
        ("xl/t.xml", texts),
    ])
}

pub fn data(name: &str) -> Vec<u8> {
    let path = format!("{}/tests/data/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

pub fn open(file: Vec<u8>, options: &ReadOptions) -> Result<Reader<Cursor<Vec<u8>>>, Error> {
    Reader::open(Cursor::new(file), options)
}

/// A cell with what it is.
pub fn say(cell: Cell<'_>) -> String {
    let text = cell.text();
    match cell {
        Cell::Empty => "-".to_owned(),
        Cell::Text(_) => format!("'{text}"),
        Cell::Error(_) => format!("!{text}"),
        Cell::Number(_)
        | Cell::Bool(_)
        | Cell::Date(_)
        | Cell::DateTime(_)
        | Cell::Time(_)
        | Cell::Duration(_) => text.into_owned(),
    }
}

/// The rows left, each as `number: cell | cell`.
pub fn rows(reader: &mut Reader<Cursor<Vec<u8>>>) -> Result<Vec<String>, Error> {
    let mut all = Vec::new();
    while let Some(row) = reader.next()? {
        let cells: Vec<String> = row.iter().map(say).collect();
        all.push(format!("{}: {}", row.number(), cells.join(" | ")));
    }
    Ok(all)
}

/// All rows of a file, or the code of what is wrong.
pub fn read(file: Vec<u8>, options: &ReadOptions) -> Result<Vec<String>, String> {
    open(file, options)
        .and_then(|mut r| rows(&mut r))
        .map_err(|e| e.to_string())
}

/// Every row is one.
pub fn bare() -> ReadOptions {
    ReadOptions {
        header: office::Header::None,
        ..ReadOptions::default()
    }
}

/// A part of a file that was made, as text.
pub fn part(file: &[u8], name: &str) -> String {
    let u32_at = |at: usize| u32::from_le_bytes(file[at..at + 4].try_into().unwrap()) as usize;
    let u16_at = |at: usize| u16::from_le_bytes(file[at..at + 2].try_into().unwrap()) as usize;
    let end = file.len() - 22;
    let mut at = u32_at(end + 16);
    while at < end {
        let len = u16_at(at + 28);
        if &file[at + 46..at + 46 + len] == name.as_bytes() {
            let head = u32_at(at + 42);
            let from = head + 30 + u16_at(head + 26) + u16_at(head + 28);
            let packed = &file[from..from + u32_at(at + 20)];
            if u16_at(at + 10) == 0 {
                return String::from_utf8(packed.to_vec()).unwrap();
            }
            let mut out = Vec::with_capacity(u32_at(at + 24) + 1);
            flate2::Decompress::new(false)
                .decompress_vec(packed, &mut out, flate2::FlushDecompress::Finish)
                .unwrap();
            return String::from_utf8(out).unwrap();
        }
        at += 46 + len + u16_at(at + 30) + u16_at(at + 32);
    }
    panic!("no part {name}");
}

#[cfg(any(feature = "edit", feature = "template"))]
pub fn has(file: &[u8], name: &str) -> bool {
    let name = [&[0, 0, 0, 0], name.as_bytes()].concat();
    let end = file.len() - 22;
    let at = u32::from_le_bytes(file[end + 16..end + 20].try_into().unwrap()) as usize;
    file[at..].windows(name.len()).any(|w| w[4..] == name[4..])
}

/// As much of a PNG as is looked at.
pub fn png(width: u32, height: u32) -> Vec<u8> {
    let mut out = b"\x89PNG\r\n\x1a\n\0\0\0\x0DIHDR".to_vec();
    out.extend(width.to_be_bytes());
    out.extend(height.to_be_bytes());
    out.extend(b"\x08\x02\0\0\0crc.\0\0\0\0IDAT");
    out
}

/// A document by what is in its body.
#[cfg(any(feature = "document", feature = "template"))]
pub fn word(body: &str) -> Vec<u8> {
    let types = r#"<Types><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#;
    let root = r#"<Relationships><Relationship Id="r" Type="http://x/officeDocument" Target="word/document.xml"/></Relationships>"#;
    let document = format!(
        r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><w:body>{body}</w:body></w:document>"#
    );
    zip(&[
        ("[Content_Types].xml", types.as_bytes()),
        ("_rels/.rels", root.as_bytes()),
        ("word/document.xml", document.as_bytes()),
    ])
}

#[cfg(feature = "edit")]
pub fn open_edit(file: Vec<u8>) -> office::Edit {
    office::Edit::open(file, 1 << 30).unwrap()
}
