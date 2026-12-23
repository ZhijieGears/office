//! Files from outside may hold anything: whatever it is, there is an answer.

use std::io::Cursor;

use office::{ReadOptions, Reader};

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

const BITS: [&[u8]; 30] = [
    b"<w:tbl>",
    b"<w:gridSpan w:val=\"999999999\"/>",
    b"<w:vMerge/>",
    b"<mergeCell ref=\"A1:XFD1048576\"/>",
    b"<w:ins w:id=\"1\">",
    b"rowspan=99999999",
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

#[cfg(feature = "template")]
fn try_template(file: &[u8]) {
    use office::{Data, List, Record, Template, TemplateOptions, Value};
    let mut all = Record::new();
    let mut list = List::new(["b"]);
    list.push([Data::Value("1".into(), Value::Int(1))]);
    list.push(["x"]);
    all.set("a", list)
        .set("b", Data::Value("2".into(), Value::Bool(true)));
    if let Ok(template) = Template::open(file, &TemplateOptions::default()) {
        let _ = template.fill(&all, Vec::new());
    }
}

#[cfg(feature = "edit")]
fn try_edit(file: &[u8]) {
    use office::{Edit, Style, Value};
    let Ok(mut edit) = Edit::open(file.to_vec(), 1 << 24) else {
        return;
    };
    let names: Vec<String> = edit.sheets().map(str::to_owned).collect();
    let bold = Style {
        bold: true,
        wrap: true,
        ..Style::default()
    };
    for name in names {
        for (row, column) in [(1, 1), (2, 0), (7, 3)] {
            let _ = edit.set(&name, row, column, Value::Text("new"));
        }
        let _ = edit.mark(&name, 1, 0, &bold, Some("note"));
    }
    let _ = edit.save(Vec::new());
}

fn try_all(file: &[u8]) {
    let _ = office::kind(Cursor::new(file));
    #[cfg(feature = "template")]
    try_template(file);
    #[cfg(feature = "edit")]
    try_edit(file);
    #[cfg(feature = "document")]
    if let Ok(document) = office::document::Document::read(file, &Default::default()) {
        let _ = (document.text(), document.markdown());
    }
    #[cfg(feature = "password")]
    let _ = file.len() > 5000 || office::unlock(file, "x").is_ok();
    for all in [false, true] {
        let options = ReadOptions {
            repeat_merged: all,
            formulas: all,
            ..ReadOptions::default()
        };
        if let Ok(mut table) = Reader::open(Cursor::new(file), &options) {
            while let Ok(Some(row)) = table.next() {
                let _: usize = row.iter().map(|c| c.text().len()).sum();
            }
            let _ = table.pictures();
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
        #[cfg(feature = "template")]
        {
            use office::{Template, TemplateOptions};
            let template = Template::open(&zip(&whole), &TemplateOptions::default()).unwrap();
            assert!(template.problems().is_empty(), "{n}");
        }
        let _ = (n, whole);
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
        "xlsx/pictures.xlsx",
        "formats/table.xls",
        "formats/table.ods",
        "kinds/a.pptx",
        "csv/detect-03.csv",
    ] {
        let file = data(name);
        for _ in 0..400 {
            try_all(&spoil(&file, &mut chance));
            try_all(&file[..chance.below(file.len())]);
        }
    }
}

/// Every number and length in a binary file may be any.
#[test]
#[cfg(feature = "formats")]
fn spoilt_bytes_of_old_files_have_an_answer() {
    let mut chance = Chance(0xD1B5_4A32_D192_ED03);
    let file = data("formats/table.xls");
    for _ in 0..20_000 {
        let mut spoilt = file.clone();
        for _ in 0..=chance.below(4) {
            let at = chance.below(spoilt.len());
            spoilt[at] = match chance.below(4) {
                0 => 0xFF,
                1 => 0,
                _ => chance.below(256) as u8,
            };
        }
        if let Ok(mut table) = Reader::open(Cursor::new(&spoilt), &ReadOptions::default()) {
            for n in 0..table.sheets().len() {
                let _ = table.sheet(&office::Pick::At(n), office::Header::None);
                while let Ok(Some(row)) = table.next() {
                    let _: usize = row.iter().map(|c| c.text().len()).sum();
                }
            }
        }
    }
    let page = b"<html><table><tr><td rowspan=2 colspan=\"3\">a &amp; b</td><td>c<br>d</tr><tr><td>&#65;</table></html>";
    for _ in 0..20_000 {
        let spoilt = spoil(page, &mut chance);
        if let Ok(mut table) = Reader::open(Cursor::new(&spoilt), &ReadOptions::default()) {
            while let Ok(Some(row)) = table.next() {
                let _: usize = row.iter().map(|c| c.text().len()).sum();
            }
        }
    }
}

/// Files of some hundred bytes that would be gigabytes if what they say were done.
#[test]
fn little_files_do_not_become_large() {
    #[cfg(feature = "formats")]
    {
        use crate::common::{bare, read};
        let content = r#"<office:document-content><office:body><office:spreadsheet><table:table table:name="S"><table:table-row table:number-rows-repeated="1048576"><table:table-cell office:value-type="float" office:value="1" table:number-columns-repeated="16384"/></table:table-row></table:table></office:spreadsheet></office:body></office:document-content>"#;
        let kind: &[u8] = b"application/vnd.oasis.opendocument.spreadsheet";
        let file = zip(&[("mimetype", kind), ("content.xml", content.as_bytes())]);
        assert_eq!(read(file, &bare()).unwrap_err(), "too_large: repeats");
        let styles = "<style>".repeat(200_000);
        let page = format!(
            "<html>{styles}<table><tr><td>{}</table>",
            "&".repeat(500_000)
        );
        assert_eq!(read(page.into_bytes(), &bare()).unwrap_err(), "no_sheet");
        // Sectors in a circle, and a size as large as can be said.
        let mut old = data("formats/table.xls");
        let at = old
            .windows(18)
            .position(|w| w == b"W\0o\0r\0k\0b\0o\0o\0k\0\0\0")
            .unwrap();
        old[at + 120..at + 124].copy_from_slice(&[0xFF, 0xFF, 0xFF, 0x7F]);
        assert_eq!(read(old, &bare()).unwrap_err(), "damaged");
    }
    #[cfg(feature = "document")]
    {
        use office::document::{Document, DocumentOptions};
        let options = DocumentOptions {
            unpacked: 1 << 20,
            ..DocumentOptions::default()
        };
        let own = data("kinds/a.docx");
        let word = |body: &str| {
            let text = format!("<w:document><w:body>{body}</w:body></w:document>");
            let mut parts = DOCUMENT.map(|n| (n, part(&own, n).into_bytes()));
            parts[2].1 = text.into();
            let whole: Vec<(&str, &[u8])> = parts.iter().map(|(n, b)| (*n, b.as_slice())).collect();
            Document::read(&zip(&whole), &options).map(|d| d.markdown().len())
        };
        let code = |body: &str| word(body).unwrap_err().to_string();
        assert_eq!(code(&"<w:p/>".repeat(100_000)), "too_large: unpacked");
        let wide = "<w:tc><w:tcPr><w:gridSpan w:val=\"999\"/></w:tcPr></w:tc>".repeat(2);
        assert_eq!(
            code(&format!("<w:tbl><w:tr>{wide}</w:tr></w:tbl>")),
            "too_large: columns"
        );
        let begin = "<w:r><w:fldChar w:fldCharType=\"begin\"/></w:r>".repeat(200);
        assert_eq!(code(&format!("<w:p>{begin}</w:p>")), "too_large: depth");
        let one = "<w:tc><w:tcPr><w:gridSpan w:val=\"999\"/></w:tcPr><w:p><w:r><w:t>x</w:t></w:r></w:p></w:tc>";
        let rows = format!("<w:tr>{one}</w:tr>").repeat(5000);
        let long = word(&format!("<w:tbl>{rows}</w:tbl>")).unwrap();
        assert!(long < 20 << 20, "{long}");
    }
}
