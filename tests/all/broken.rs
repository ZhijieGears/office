//! Files from outside may hold anything: whatever it is, there is an answer.

use std::io::Cursor;

use office::{Data, List, ReadOptions, Reader, Record, Template, TemplateOptions, Value};

use crate::common::{book, data, part, zip};

/// Numbers that look like chance and are always the same.
struct Chance(u64);

impl Chance {
    fn below(&mut self, most: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % most.max(1) as u64) as usize
    }
}

const BITS: [&[u8]; 24] = [
    b"<",
    b">",
    b"\"",
    b"/",
    b"&",
    b"&#0;",
    b"{{",
    b"}}",
    b"{{#a}}",
    b"{{/a}}",
    b"{{b.number}}",
    b"{{image:c}}",
    b"<row r=\"3\">",
    b"</row>",
    b"<c r=\"XFD1048576\">",
    b"</c>",
    b"<f>SUM(A1:B2)</f>",
    b"ref=\"A1:B9\"",
    b"</w:p>",
    b"<w:p>",
    b"<w:tr>",
    b"\xFF",
    b"99999999999",
    b"",
];

/// Puts something where something else was, a few times.
fn spoil(bytes: &[u8], chance: &mut Chance) -> Vec<u8> {
    let mut out = bytes.to_vec();
    for _ in 0..=chance.below(3) {
        let from = chance.below(out.len());
        let to = (from + chance.below(12)).min(out.len());
        out.splice(from..to, BITS[chance.below(BITS.len())].iter().copied());
    }
    out
}

fn try_all(file: &[u8]) {
    let mut all = Record::new();
    let mut list = List::new(["b"]);
    list.push([Data::Value("1".into(), Value::Int(1))]);
    list.push(["x"]);
    all.set("a", list)
        .set("b", Data::Value("2".into(), Value::Bool(true)));
    let _ = office::kind(Cursor::new(file));
    if let Ok(template) = Template::open(file, &TemplateOptions::default()) {
        let _ = template.fill(&all, Vec::new());
    }
    if let Ok(mut table) = Reader::open(Cursor::new(file), &ReadOptions::default()) {
        while let Ok(Some(row)) = table.next() {
            let _: usize = row.iter().map(|c| c.text().len()).sum();
        }
    }
}

const WORKBOOK: [&str; 6] = [
    "[Content_Types].xml",
    "_rels/.rels",
    "xl/workbook.xml",
    "xl/_rels/workbook.xml.rels",
    "xl/s.xml",
    "xl/t.xml",
];
const DOCUMENT: [&str; 3] = ["[Content_Types].xml", "_rels/.rels", "word/document.xml"];

#[test]
fn a_spoilt_file_has_an_answer() {
    let mut chance = Chance(0x2545_F491_4F6C_DD1D);
    let rows = "<row r=\"1\"><c r=\"A1\" t=\"s\"><v>0</v></c><c r=\"B1\"><f t=\"shared\" si=\"0\" ref=\"B1:B2\">SUM(A1:A2)+S!A2</f><v>3</v></c><c r=\"C1\" t=\"inlineStr\"><is><r><rPr/><t>{{/a}}</t></r></is></c></row><row r=\"2\"><c r=\"B2\"><f t=\"shared\" si=\"0\"/></c></row>";
    let workbook = book(rows, "<si><t>{{#a}}{{b.number}}</t></si>");
    let document = "<w:document xmlns:w=\"m\"><w:body><w:tbl><w:tr><w:tc><w:p><w:r><w:t>{{#a}}{{b}}</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>{{/a}}</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p><w:r><w:t>{{</w:t></w:r><w:r><w:t>b}}</w:t></w:r></w:p></w:body></w:document>";
    let own = data("kinds/a.docx");
    let mut files = Vec::new();
    files.push(
        WORKBOOK
            .map(|n| (n, part(&workbook, n).into_bytes()))
            .to_vec(),
    );
    let mut parts = DOCUMENT.map(|n| (n, part(&own, n).into_bytes()));
    parts[2].1 = document.into();
    files.push(parts.to_vec());
    for (n, parts) in files.iter().enumerate() {
        let whole: Vec<(&str, &[u8])> = parts.iter().map(|(n, b)| (*n, b.as_slice())).collect();
        let template = Template::open(&zip(&whole), &TemplateOptions::default()).unwrap();
        assert!(template.problems().is_empty(), "{n}");
        for _ in 0..3000 {
            let mut spoilt = parts.clone();
            let at = if chance.below(4) == 0 {
                chance.below(parts.len())
            } else {
                parts.len() - 1 - chance.below(2)
            };
            spoilt[at].1 = spoil(&spoilt[at].1, &mut chance);
            let spoilt: Vec<(&str, &[u8])> =
                spoilt.iter().map(|(n, b)| (*n, b.as_slice())).collect();
            try_all(&zip(&spoilt));
        }
    }
}

#[test]
fn a_spoilt_archive_has_an_answer() {
    let mut chance = Chance(0x9E37_79B9_7F4A_7C15);
    for name in [
        "kinds/a.docx",
        "kinds/a.xls",
        "kinds/locked.xlsx",
        "xlsx/openpyxl.xlsx",
        "csv/detect-03.csv",
    ] {
        let file = data(name);
        for _ in 0..400 {
            try_all(&spoil(&file, &mut chance));
            try_all(&file[..chance.below(file.len())]);
        }
    }
}
