use jiff::civil::{date, datetime};
use office::{Data, Kind, List, Record, Template, TemplateOptions, Value};

use crate::common::{ROOT, TYPES, bare, has, open, part, rows, zip};

const RELATIONS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// What a workbook is made of.
#[derive(Default)]
struct Book<'a> {
    rows: &'a str,
    tail: &'a str,
    head: &'a str,
    /// The rows of a second sheet, `Sum`.
    other: &'a str,
    names: &'a str,
    /// Relations of the first sheet, and parts.
    links: &'a str,
    parts: &'a [(&'a str, &'a str)],
}

fn file(book: &Book<'_>) -> Vec<u8> {
    let workbook = format!(
        "<workbook xmlns:r=\"{RELATIONS}\"><sheets><sheet name=\"My data\" sheetId=\"1\" r:id=\"a\"/><sheet name=\"Sum\" sheetId=\"2\" r:id=\"b\"/></sheets><definedNames>{}</definedNames></workbook>",
        book.names
    );
    let link = |id: &str, kind: &str, to: &str| {
        format!("<Relationship Id=\"{id}\" Type=\"{RELATIONS}/{kind}\" Target=\"{to}\"/>")
    };
    let relations = format!(
        "<Relationships>{}{}{}{}</Relationships>",
        link("a", "worksheet", "s1.xml"),
        link("b", "worksheet", "s2.xml"),
        link("c", "styles", "styles.xml"),
        link("d", "calcChain", "calc.xml"),
    );
    let one = format!(
        "<worksheet><dimension ref=\"A1\"/>{}<sheetData>{}</sheetData>{}</worksheet>",
        book.head, book.rows, book.tail
    );
    let two = format!(
        "<worksheet><sheetData>{}</sheetData></worksheet>",
        book.other
    );
    let styles = "<styleSheet><numFmts><numFmt numFmtId=\"164\" formatCode=\"dd/mm/yy\"/></numFmts><cellXfs count=\"3\"><xf numFmtId=\"0\"/><xf numFmtId=\"0\" fontId=\"1\"><alignment/></xf><xf numFmtId=\"164\"/></cellXfs></styleSheet>";
    let links = format!("<Relationships>{}</Relationships>", book.links);
    let types = TYPES.replace(
        "</Types>",
        "<Override PartName=\"/xl/calc.xml\" ContentType=\"x\"/></Types>",
    );
    let mut parts: Vec<(&str, &[u8])> = vec![
        ("[Content_Types].xml", types.as_bytes()),
        ("_rels/.rels", ROOT.as_bytes()),
        ("xl/workbook.xml", workbook.as_bytes()),
        ("xl/_rels/workbook.xml.rels", relations.as_bytes()),
        ("xl/s1.xml", one.as_bytes()),
        ("xl/s2.xml", two.as_bytes()),
        ("xl/styles.xml", styles.as_bytes()),
        ("xl/calc.xml", b"<calcChain/>"),
    ];
    if !book.links.is_empty() {
        parts.push(("xl/_rels/s1.xml.rels", links.as_bytes()));
    }
    parts.extend(book.parts.iter().map(|(n, t)| (*n, t.as_bytes())));
    zip(&parts)
}

/// Rows from 1 on, of cells written `text`, `=formula`, `12` or nothing.
fn cells(all: &[&[&str]]) -> String {
    let mut out = String::new();
    for (n, row) in all.iter().enumerate() {
        let n = n + 1;
        out.push_str(&format!("<row r=\"{n}\" ht=\"15\">"));
        for (c, cell) in row.iter().enumerate() {
            let at = format!("{}{n}", char::from(b'A' + c as u8));
            if let Some(f) = cell.strip_prefix('=') {
                out.push_str(&format!("<c r=\"{at}\"><f>{f}</f><v>99</v></c>"));
            } else if cell.parse::<f64>().is_ok() {
                out.push_str(&format!("<c r=\"{at}\"><v>{cell}</v></c>"));
            } else if !cell.is_empty() {
                out.push_str(&format!(
                    "<c r=\"{at}\" s=\"1\" t=\"inlineStr\"><is><t>{cell}</t></is></c>"
                ));
            }
        }
        out.push_str("</row>");
    }
    out
}

fn sample(count: usize) -> Record<'static> {
    let mut lines = List::new(["item", "price", "parts"]);
    for n in 0..count {
        let mut parts = List::new(["part"]);
        for p in 0..n {
            parts.push([format!("p{p}")]);
        }
        let price = Data::Value(
            format!("€ {n}").into(),
            Value::Money(n as i64 * 100 + 5, "EUR"),
        );
        lines.push([format!("=i{n}").into(), price, parts.into()]);
    }
    let mut all = Record::new();
    all.set("name", "Ann & Co")
        .set("lines", lines)
        .set("none", "");
    all.set(
        "day",
        Data::Value("5 March".into(), Value::Date(date(2026, 3, 5))),
    );
    all.set(
        "at",
        Data::Value(
            "noon".into(),
            Value::DateTime(datetime(2026, 3, 5, 12, 0, 0, 0)),
        ),
    );
    all.set("paid", Data::Value("yes".into(), Value::Bool(true)));
    all.set("photo", Data::Picture(PNG.into()));
    all
}

/// 96 by 48 dots.
const PNG: &[u8] =
    b"\x89PNG\r\n\x1a\n\0\0\0\x0DIHDR\0\0\0\x60\0\0\0\x30\x08\x02\0\0\0crc.\0\0\0\0IDAT";

fn fill(book: &Book<'_>, count: usize) -> Vec<u8> {
    let template = Template::open(&file(book), &TemplateOptions::default()).unwrap();
    assert_eq!(template.problems(), []);
    let out = template.fill(&sample(count), Vec::new()).unwrap();
    assert_eq!(out, template.fill(&sample(count), Vec::new()).unwrap());
    assert_eq!(
        office::kind(std::io::Cursor::new(&out)).unwrap(),
        Kind::Xlsx
    );
    out
}

/// The rows as our own reader sees them, with formulas behind their cells.
fn seen(file: &[u8], sheet: usize) -> Vec<String> {
    let mut reader = open(file.to_vec(), &bare()).unwrap();
    reader
        .sheet(&office::Pick::At(sheet), office::Header::None)
        .unwrap();
    rows(&mut reader).unwrap()
}

fn formulas(file: &[u8], name: &str) -> Vec<String> {
    let text = part(file, name);
    let mut all = Vec::new();
    for cell in text.split("<c r=\"").skip(1) {
        let at = &cell[..cell.find('"').unwrap()];
        if let Some((_, rest)) = cell.split_once("<f") {
            let rest = &rest[rest.find('>').unwrap() + 1..];
            all.push(format!("{at}={}", &rest[..rest.find("</f>").unwrap()]));
        }
    }
    all
}

#[test]
fn cells_become_texts_and_values() {
    let rows = cells(&[
        &["To {{name}}", "{{name}}", "{{none}}", "{{missing}}"],
        &[
            "{{day}}",
            "{{day.number}}",
            "{{at.number}}",
            "{{paid.number}}",
            "{{name.number}}",
        ],
        &["{{#lines}}{{item}};{{/lines}}", "plain", "12"],
    ]);
    // The cell that shows days its own way keeps it.
    let rows = rows.replace("<c r=\"C2\" s=\"1\"", "<c r=\"C2\" s=\"2\"");
    let out = fill(
        &Book {
            rows: &rows,
            ..Book::default()
        },
        2,
    );
    assert_eq!(
        seen(&out, 0),
        [
            "1: 'To Ann & Co | 'Ann & Co",
            "2: '5 March | 2026-03-05 | 2026-03-05T12:00:00 | true | 'Ann & Co",
            "3: '=i0;=i1; | 'plain | 12",
        ]
    );
    let sheet = part(&out, "xl/s1.xml");
    // Row 1 may grow with its text, row 3 has it as well; no cell says how large the sheet is.
    assert!(
        !sheet.contains("dimension") && !sheet.contains("ht="),
        "{sheet}"
    );
    assert!(
        sheet.contains("<c r=\"B2\" s=\"3\"><v>46086</v></c>"),
        "{sheet}"
    );
    assert!(
        sheet.contains("<c r=\"C2\" s=\"2\"><v>46086.5</v></c>"),
        "{sheet}"
    );
    let styles = part(&out, "xl/styles.xml");
    assert!(styles.contains("count=\"7\""));
    assert!(
        styles
            .contains("<xf numFmtId=\"14\" fontId=\"1\" applyNumberFormat=\"1\"><alignment/></xf>"),
        "{styles}"
    );
    // What was reckoned before is reckoned again.
    let workbook = part(&out, "xl/workbook.xml");
    assert!(workbook.contains("<calcPr fullCalcOnLoad=\"1\"/>"));
    assert!(!has(&out, "xl/calc.xml") && !part(&out, "[Content_Types].xml").contains("calc.xml"));
}

const ORDER: &[&[&str]] = &[
    &["Order {{name}}"],
    &["Item", "Price", "Double"],
    &[
        "{{#lines}}{{item}}",
        "{{price.number}}",
        "=B3*2",
        "{{/lines}}",
    ],
    &[
        "Total",
        "=SUM(B3:B3)+SUM(B3)+COUNT(B2:B4)",
        "=B3",
        "=SUM(C3)*$B$1",
    ],
];

#[test]
fn rows_are_repeated_and_all_else_follows() {
    let rows = cells(ORDER);
    let tail = "<autoFilter ref=\"A2:C3\"/><mergeCells count=\"2\"><mergeCell ref=\"C3:D3\"/><mergeCell ref=\"A4:A5\"/></mergeCells>\
        <conditionalFormatting sqref=\"B3 A4\"><cfRule type=\"expression\"><formula>B3&gt;$B$4</formula></cfRule></conditionalFormatting>\
        <dataValidations count=\"1\"><dataValidation sqref=\"A3:A3\"><formula1>$A$4</formula1></dataValidation></dataValidations>\
        <hyperlinks><hyperlink ref=\"A3\" r:id=\"x\"/></hyperlinks><rowBreaks count=\"1\"><brk id=\"4\"/></rowBreaks>\
        <extLst><ext><x14:conditionalFormattings><x14:conditionalFormatting><x14:cfRule><xm:f>B3</xm:f></x14:cfRule><xm:sqref>B3</xm:sqref></x14:conditionalFormatting></x14:conditionalFormattings></ext></extLst>";
    let other = cells(&[&[
        "='My data'!B4+Sum!A1+'My data'!B3",
        "=SUM('My data'!$B$3:$B$3)",
    ]]);
    let names = "<definedName name=\"Total\">'My data'!$B$4</definedName><definedName name=\"Lines\">'My data'!$A$3:$B$3</definedName>";
    let book = Book {
        rows: &rows,
        tail,
        other: &other,
        names,
        ..Book::default()
    };
    let out = fill(&book, 3);
    assert_eq!(
        seen(&out, 0),
        [
            "1: 'Order Ann & Co",
            "2: 'Item | 'Price | 'Double",
            "3: '=i0 | 0.05",
            "4: '=i1 | 1.05",
            "5: '=i2 | 2.05",
            "6: 'Total"
        ]
    );
    assert_eq!(
        formulas(&out, "xl/s1.xml"),
        [
            "C3=B3*2",
            "C4=B4*2",
            "C5=B5*2",
            "B6=SUM(B3:B5)+SUM(B3:B5)+COUNT(B2:B6)",
            "C6=B3",
            "D6=SUM(C3:C5)*$B$1"
        ]
    );
    assert_eq!(
        formulas(&out, "xl/s2.xml"),
        [
            "A1='My data'!B6+Sum!A1+'My data'!B3",
            "B1=SUM('My data'!$B$3:$B$5)"
        ]
    );
    let sheet = part(&out, "xl/s1.xml");
    let tail = &sheet[sheet.find("</sheetData>").unwrap() + 12..];
    assert_eq!(
        tail,
        "<autoFilter ref=\"A2:C5\"/><mergeCells count=\"4\"><mergeCell ref=\"C3:D3\"/><mergeCell ref=\"C4:D4\"/><mergeCell ref=\"C5:D5\"/><mergeCell ref=\"A6:A7\"/></mergeCells>\
        <conditionalFormatting sqref=\"B3:B5 A6\"><cfRule type=\"expression\"><formula>B3&gt;$B$6</formula></cfRule></conditionalFormatting>\
        <dataValidations count=\"1\"><dataValidation sqref=\"A3:A5\"><formula1>$A$6</formula1></dataValidation></dataValidations>\
        <hyperlinks><hyperlink ref=\"A3\" r:id=\"x\"/><hyperlink ref=\"A4\" r:id=\"x\"/><hyperlink ref=\"A5\" r:id=\"x\"/></hyperlinks><rowBreaks count=\"1\"><brk id=\"6\"/></rowBreaks>\
        <extLst><ext><x14:conditionalFormattings><x14:conditionalFormatting><x14:cfRule><xm:f>B3</xm:f></x14:cfRule><xm:sqref>B3:B5</xm:sqref></x14:conditionalFormatting></x14:conditionalFormattings></ext></extLst></worksheet>"
    );
    let workbook = part(&out, "xl/workbook.xml");
    assert!(
        workbook.contains(">'My data'!$B$6<") && workbook.contains(">'My data'!$A$3:$B$5<"),
        "{workbook}"
    );
    // Without lines the row is gone: sums are of an empty cell, one cell that is gone is an error as in Excel.
    let out = fill(&book, 0);
    assert_eq!(
        seen(&out, 0),
        [
            "1: 'Order Ann & Co",
            "2: 'Item | 'Price | 'Double",
            "3: 'Total"
        ]
    );
    assert_eq!(
        formulas(&out, "xl/s1.xml"),
        [
            "B3=SUM(B1048576:B1048576)+SUM(B1048576)+COUNT(B2:B3)",
            "C3=#REF!",
            "D3=SUM(C1048576)*$B$1"
        ]
    );
    assert!(part(&out, "xl/workbook.xml").contains(">'My data'!$A$1048576:$B$1048576<"));
    let sheet = part(&out, "xl/s1.xml");
    let tail = &sheet[sheet.find("</sheetData>").unwrap() + 12..];
    assert_eq!(
        tail,
        "<autoFilter ref=\"A2:C2\"/><mergeCells count=\"1\"><mergeCell ref=\"A3:A4\"/></mergeCells>\
        <conditionalFormatting sqref=\"A3\"><cfRule type=\"expression\"><formula>#REF!&gt;$B$3</formula></cfRule></conditionalFormatting>\
        <rowBreaks count=\"1\"><brk id=\"3\"/></rowBreaks><extLst><ext></ext></extLst></worksheet>"
    );
}

#[test]
fn sections_nest_and_rows_with_only_marks_go() {
    let rows = cells(&[
        &["{{#lines}}"],
        &["{{item}}", "=SUM(B4:B4)"],
        &["{{#parts}}"],
        &["{{part}} of {{item}}", "1", "=B2+B4"],
        &["{{/parts}}"],
        &["{{/lines}}"],
        &["{{?none}}no", "{{/none}}"],
        &["{{^none}}yes", "=SUM(B4:B4)", "{{/none}}"],
    ]);
    let out = fill(
        &Book {
            rows: &rows,
            ..Book::default()
        },
        3,
    );
    assert_eq!(
        seen(&out, 0),
        [
            "1: '=i0",
            "2: '=i1",
            "3: 'p0 of =i1 | 1",
            "4: '=i2",
            "5: 'p0 of =i2 | 1",
            "6: 'p1 of =i2 | 1",
            "7: 'yes"
        ]
    );
    assert_eq!(
        formulas(&out, "xl/s1.xml"),
        [
            "B1=SUM(B1048576:B1048576)",
            "B2=SUM(B3:B3)",
            "C3=B2+B3",
            "B4=SUM(B5:B6)",
            "C5=B4+B5",
            "C6=B4+B6",
            "B7=SUM(B3:B3,B5:B6)",
        ]
    );
}

#[test]
fn shared_and_array_formulas_follow() {
    let rows = "<row r=\"1\"><c r=\"A1\"><f t=\"shared\" ref=\"A1:A3\" si=\"0\">B1+$B$3</f><v>1</v></c></row>\
        <row r=\"2\"><c r=\"A2\"><f t=\"shared\" si=\"0\"/><v>1</v></c><c r=\"B2\" t=\"inlineStr\"><is><t>{{#lines}}{{item}}</t></is></c><c r=\"C2\" t=\"inlineStr\"><is><t>{{/lines}}</t></is></c></row>\
        <row r=\"3\"><c r=\"A3\"><f t=\"shared\" si=\"0\"/><v>1</v></c><c r=\"D3\"><f t=\"array\" ref=\"D3:D4\">B1:B2</f><v>1</v></c></row>";
    let out = fill(
        &Book {
            rows,
            ..Book::default()
        },
        2,
    );
    assert_eq!(
        formulas(&out, "xl/s1.xml"),
        [
            "A1=B1+$B$4",
            "A2=B2+$B$4",
            "A3=B3+$B$4",
            "A4=B4+$B$4",
            "D4=B1:B3"
        ]
    );
    assert!(part(&out, "xl/s1.xml").contains("<f t=\"array\" ref=\"D4:D5\">"));
}

#[test]
fn tables_comments_drawings_and_charts_follow() {
    let rows = cells(ORDER);
    let link = |id: &str, kind: &str, to: &str| {
        format!("<Relationship Id=\"{id}\" Type=\"{RELATIONS}/{kind}\" Target=\"{to}\"/>")
    };
    let links = [
        link("t", "table", "t.xml"),
        link("c", "comments", "c.xml"),
        link("v", "vmlDrawing", "v.vml"),
        link("d", "drawing", "d.xml"),
    ]
    .concat();
    let chart = format!(
        "<Relationships>{}</Relationships>",
        link("h", "chart", "h.xml")
    );
    let parts = [
        (
            "xl/t.xml",
            "<table ref=\"A2:C3\"><autoFilter ref=\"A2:C3\"/></table>",
        ),
        (
            "xl/c.xml",
            "<comments><commentList><comment ref=\"A3\"/><comment ref=\"B4\"/></commentList></comments>",
        ),
        (
            "xl/v.vml",
            "<xml><br><v:shape id=\"1\"><x:Row>2</x:Row></v:shape><v:shape id=\"2\"><x:Row>3</x:Row></v:shape></xml>",
        ),
        (
            "xl/d.xml",
            "<xdr:wsDr><xdr:from><xdr:row>5</xdr:row></xdr:from><xdr:to><xdr:row>9</xdr:row></xdr:to></xdr:wsDr>",
        ),
        ("xl/_rels/d.xml.rels", chart.as_str()),
        (
            "xl/h.xml",
            "<c:chart><c:val><c:numRef><c:f>'My data'!$B$3:$B$3</c:f><c:numCache>1</c:numCache></c:numRef></c:val></c:chart>",
        ),
    ];
    let book = Book {
        rows: &rows,
        links: &links,
        parts: &parts,
        ..Book::default()
    };
    let out = fill(&book, 3);
    assert_eq!(
        part(&out, "xl/t.xml"),
        "<table ref=\"A2:C5\"><autoFilter ref=\"A2:C5\"></autoFilter></table>"
            .replace("></autoFilter>", "/>")
    );
    assert_eq!(
        part(&out, "xl/c.xml"),
        "<comments><commentList><comment ref=\"A3\"/><comment ref=\"B6\"/></commentList></comments>"
    );
    assert_eq!(
        part(&out, "xl/v.vml"),
        parts[2].1.replace("Row>3<", "Row>5<")
    );
    assert_eq!(
        part(&out, "xl/d.xml"),
        parts[3].1.replace(">5<", ">7<").replace(">9<", ">11<")
    );
    assert_eq!(
        part(&out, "xl/h.xml"),
        "<c:chart><c:val><c:numRef><c:f>'My data'!$B$3:$B$5</c:f></c:numRef></c:val></c:chart>"
    );
    // A table cannot be without a row: an empty one stays.
    let out = fill(&book, 0);
    assert_eq!(part(&out, "xl/t.xml"), parts[0].1);
    assert_eq!(
        seen(&out, 0),
        [
            "1: 'Order Ann & Co",
            "2: 'Item | 'Price | 'Double",
            "4: 'Total"
        ]
    );
}

#[test]
fn pictures_stand_over_their_cells() {
    let rows = cells(&[
        &["{{image:photo}}"],
        &[
            "{{#lines}}{{image:photo 10mm}}",
            "{{image:gone}}",
            "{{/lines}}",
        ],
    ]);
    let head = "<sheetFormatPr defaultRowHeight=\"15\"/><cols><col min=\"1\" max=\"1\" width=\"6\"/></cols>";
    let tail = "<mergeCells><mergeCell ref=\"A1:B1\"/></mergeCells><pageMargins/><legacyDrawing r:id=\"z\"/>";
    let book = Book {
        rows: &rows,
        head,
        tail,
        ..Book::default()
    };
    let out = fill(&book, 2);
    let drawing = part(&out, "xl/drawings/filled0-0.xml");
    let anchors: Vec<&str> = drawing
        .split("<xdr:row>")
        .skip(1)
        .map(|t| &t[..t.find("</xdr:ext>").unwrap_or(t.find("<xdr:pic>").unwrap())])
        .collect();
    // The first is as high as its row is, but for a pixel on each side; the others as asked for.
    assert_eq!(anchors.len(), 3);
    assert!(
        anchors[0].starts_with("0<") && anchors[0].contains("cx=\"342900\" cy=\"171450\""),
        "{anchors:?}"
    );
    assert!(
        anchors[1].starts_with("1<") && anchors[1].contains("cx=\"360000\" cy=\"180000\""),
        "{anchors:?}"
    );
    assert!(anchors[2].starts_with("2<"));
    let sheet = part(&out, "xl/s1.xml");
    assert!(
        sheet.contains("<pageMargins/><drawing xmlns:r=")
            && sheet.ends_with("<legacyDrawing r:id=\"z\"/></worksheet>"),
        "{sheet}"
    );
    assert!(part(&out, "xl/_rels/s1.xml.rels").contains("Target=\"/xl/drawings/filled0-0.xml\""));
    assert!(
        part(&out, "xl/drawings/_rels/filled0-0.xml.rels")
            .contains("Target=\"/xl/media/filled0-1.png\"")
    );
    let types = part(&out, "[Content_Types].xml");
    assert!(types.contains("/xl/drawings/filled0-0.xml") && types.contains("image/png"));
    // A sheet with a drawing keeps what is in it.
    let link = format!("<Relationship Id=\"d\" Type=\"{RELATIONS}/drawing\" Target=\"d.xml\"/>");
    let parts = [(
        "xl/d.xml",
        "<xdr:wsDr><xdr:from><xdr:row>5</xdr:row></xdr:from></xdr:wsDr>",
    )];
    let book = Book {
        links: &link,
        parts: &parts,
        ..book
    };
    let out = fill(&book, 2);
    let drawing = part(&out, "xl/d.xml");
    assert!(
        drawing
            .starts_with("<xdr:wsDr><xdr:from><xdr:row>6</xdr:row></xdr:from><xdr:oneCellAnchor"),
        "{drawing}"
    );
    assert!(part(&out, "xl/_rels/d.xml.rels").contains("filled0-1.png"));
    assert_eq!(
        part(&out, "xl/_rels/s1.xml.rels"),
        format!("<Relationships>{link}</Relationships>")
    );
}

#[test]
fn what_is_printed_around_the_pages_is_filled() {
    let tail = "<headerFooter><oddHeader>&amp;L{{name}}&amp;R&amp;P</oddHeader></headerFooter>";
    let out = fill(
        &Book {
            rows: "",
            tail,
            ..Book::default()
        },
        0,
    );
    assert!(
        part(&out, "xl/s1.xml")
            .contains("<oddHeader>&amp;LAnn &amp;&amp; Co&amp;R&amp;P</oddHeader>")
    );
}

#[test]
fn every_wrong_mark_is_said_with_its_cell() {
    let problems = |rows: &[&[&str]], book: Book<'_>| -> Vec<String> {
        let rows = cells(rows);
        let made = Template::open(
            &file(&Book {
                rows: &rows,
                ..book
            }),
            &TemplateOptions::default(),
        );
        made.unwrap()
            .problems()
            .iter()
            .map(ToString::to_string)
            .collect()
    };
    let none = Book::default;
    for (rows, is) in [
        (
            &[&["", "{{a"][..]][..],
            &["unfinished: {{a in My data!B1"][..],
        ),
        (&[&["{{#a}}"]], &["not_closed: {{#a}} in My data!A1"]),
        (&[&["{{/a}}"]], &["not_opened: {{/a}} in My data!A1"]),
        (
            &[&["=A2&amp;\"{{a}}\""]],
            &["misplaced: A2&\"{{a}}\" in My data!A1"],
        ),
        (
            &[&["see {{image:a}}"]],
            &["misplaced: {{image:a}} in My data!A1"],
        ),
        (
            &[&["{{#a}}", "{{/a}}{{#b}}", "{{/b}}"]],
            &["crossed: {{#b}} in My data!B1"],
        ),
        (&[&["{{#a}}", "{{#b}}"], &["{{/b}}", "{{/a}}"]], &[]),
    ] {
        assert_eq!(problems(rows, none()), is);
    }
    let tail = "<headerFooter><oddHeader>{{#a}}</oddHeader></headerFooter>";
    assert_eq!(
        problems(&[], Book { tail, ..none() }),
        ["misplaced: {{#a}} in My data, header or footer"]
    );
    let link = format!("<Relationship Id=\"d\" Type=\"{RELATIONS}/table\" Target=\"t.xml\"/>");
    let book = Book {
        links: &link,
        parts: &[("xl/t.xml", "<table ref=\"A1:B2\"/>")],
        ..none()
    };
    assert_eq!(
        problems(&[&["{{#a}}{{b}}"], &["{{/a}}"]], book),
        [
            "misplaced: {{#a}} in My data!A1",
            "misplaced: {{b}} in My data!A1"
        ]
    );
}

#[test]
fn what_does_not_fit_is_an_error() {
    let fill = |cell: &str, field: &'static str, data: Data<'static>| {
        let rows = cells(&[&[cell]]);
        let template = Template::open(
            &file(&Book {
                rows: &rows,
                ..Book::default()
            }),
            &TemplateOptions::default(),
        )
        .unwrap();
        let mut all = Record::new();
        all.set(field, data);
        template
            .fill(&all, Vec::new())
            .map(|_| ())
            .unwrap_err()
            .to_string()
    };
    assert_eq!(
        fill("{{a}}", "a", "x".repeat(32_768).into()),
        "bad_value: long in row 1, column 0"
    );
    assert_eq!(
        fill(
            "{{a.number}}",
            "a",
            Data::Value("".into(), Value::Number("1,5"))
        ),
        "bad_value: number in row 1, column 0"
    );
    assert_eq!(
        fill("x {{a.number}}", "a", Data::Value("".into(), Value::Int(1))),
        "bad_data: {{a.number}}"
    );
    let rows = cells(&[&["{{#lines}}", "{{/lines}}"], &["{{#lines}}", "{{/lines}}"]]);
    let template = Template::open(
        &file(&Book {
            rows: &rows,
            ..Book::default()
        }),
        &TemplateOptions::default(),
    )
    .unwrap();
    let mut lines = List::new(["a"]);
    for _ in 0..600_000 {
        lines.push(["x"]);
    }
    let mut all = Record::new();
    all.set("lines", lines);
    let code = |options: TemplateOptions| {
        let made = Template::open(
            &file(&Book {
                rows: &rows,
                ..Book::default()
            }),
            &options,
        )
        .unwrap();
        made.fill(&all, Vec::new()).unwrap_err().to_string()
    };
    assert_eq!(
        template.fill(&all, Vec::new()).unwrap_err().to_string(),
        "too_large: repeats"
    );
    let more = TemplateOptions {
        repeats: 1 << 40,
        ..TemplateOptions::default()
    };
    assert_eq!(code(more), "too_large: rows");
}

/// The rows of the places in the brackets of a function.
fn rows_of(formula: &str) -> Vec<u32> {
    let inside = &formula[formula.find('(').unwrap() + 1..formula.len() - 1];
    let mut all = Vec::new();
    for place in inside
        .split(',')
        .filter(|p| p.starts_with(char::is_alphabetic))
    {
        let row = |p: &str| {
            p.trim_start_matches(char::is_alphabetic)
                .parse::<u32>()
                .unwrap()
        };
        let (first, last) = place.split_once(':').unwrap_or((place, place));
        all.extend(row(first)..=row(last));
    }
    all
}

/// Whichever groups are empty: a total has every line once, and no sum of a group.
#[test]
fn a_total_over_groups_is_of_their_lines_only() {
    let rows = cells(&[
        &["=COUNT(B3)", "=SUM(B3)"],
        &["{{#groups}}{{name}}"],
        &["{{#lines}}", "{{v.number}}", "{{/lines}}"],
        &["{{name}}", "=SUM(B3)", "=SUBTOTAL(9,B3)", "{{/groups}}"],
        &["all", "=SUM(B3)", "=SUBTOTAL(9,B3)", "=MAX(B3)"],
    ]);
    let book = Book {
        rows: &rows,
        ..Book::default()
    };
    let template = Template::open(&file(&book), &TemplateOptions::default()).unwrap();
    assert_eq!(template.problems(), []);
    for groups in [
        &[1, 0][..],
        &[0, 1],
        &[0, 0],
        &[],
        &[2],
        &[2, 0, 1],
        &[0, 2, 0],
        &[0, 0, 3],
        &[3, 0, 0],
        &[1, 1, 1],
        &[0, 1, 0, 2, 0],
    ] {
        let mut all = List::new(["name", "lines"]);
        for (n, count) in groups.iter().enumerate() {
            let mut lines = List::new(["v"]);
            for v in 0..*count {
                lines.push([Data::Value("x".into(), Value::Int(v + 1))]);
            }
            all.push([format!("g{n}").into(), Data::from(lines)]);
        }
        let mut data = Record::new();
        data.set("groups", all);
        let out = template.fill(&data, Vec::new()).unwrap();
        // One row for the name of a group, one for each line, one for the sum.
        let mut row = 2;
        let mut lines = Vec::new();
        for count in groups {
            lines.extend((0..*count as u32).map(|n| row + 1 + n));
            row += *count as u32 + 2;
        }
        let formulas = formulas(&out, "xl/s1.xml");
        let own = |at: &str| {
            let begin = format!("{at}=");
            let found = formulas.iter().find_map(|f| f.strip_prefix(&begin));
            // Rows below the last are empty.
            let mut rows = rows_of(found.unwrap_or_else(|| panic!("{at}: {formulas:?}")));
            rows.retain(|r| *r < 1_000);
            rows
        };
        for at in [
            "A1".to_owned(),
            "B1".into(),
            format!("B{row}"),
            format!("C{row}"),
            format!("D{row}"),
        ] {
            // The name of a group stands in another column.
            let mut rows = own(&at);
            if !at.starts_with('C') {
                rows.retain(|r| {
                    lines.contains(r)
                        || seen(&out, 0)
                            .iter()
                            .any(|s| s.starts_with(&format!("{r}: ")) && !s.contains("'g"))
                });
            }
            assert_eq!(rows, lines, "{groups:?} {at}: {formulas:?}");
        }
    }
}

/// `=B2+A3` in a line goes on from the line before.
#[test]
fn a_balance_runs_from_line_to_line() {
    let rows = |formula: &str| {
        cells(&[
            &["before", "100"],
            &[
                "{{#lines}}{{item}}",
                formula,
                "{{price.number}}",
                "{{/lines}}",
            ],
            &["after", "=B2"],
        ])
    };
    let made = |formula: &str| {
        let rows = rows(formula);
        let book = Book {
            rows: &rows,
            ..Book::default()
        };
        formulas(&fill(&book, 3), "xl/s1.xml")
    };
    assert_eq!(made("=B1+C2")[..3], ["B2=B1+C2", "B3=B2+C3", "B4=B3+C4"]);
    assert_eq!(
        made("=B$1+C2")[..3],
        ["B2=B$1+C2", "B3=B$1+C3", "B4=B$1+C4"]
    );
    assert_eq!(
        made("=SUM(C$2:C2)+B$1")[..3],
        [
            "B2=SUM(C$2:C2)+B$1",
            "B3=SUM(C$2:C3)+B$1",
            "B4=SUM(C$2:C4)+B$1"
        ]
    );
    // Opened with what the line before was closed with.
    let rows = cells(&[
        &["", "", "100"],
        &[
            "{{#lines}}{{item}}",
            "=C1",
            "=B2+D2",
            "{{price.number}}",
            "{{/lines}}",
        ],
    ]);
    let book = Book {
        rows: &rows,
        ..Book::default()
    };
    assert_eq!(
        formulas(&fill(&book, 3), "xl/s1.xml"),
        [
            "B2=C1", "C2=B2+D2", "B3=C2", "C3=B3+D3", "B4=C3", "C4=B4+D4"
        ]
    );
    // Something to reckon with above the lines is meant as it stands, as a part of a total is.
    let shares = |above: &str, formula: &str| {
        cells(&[
            &["all", above],
            &[
                "{{#lines}}{{item}}",
                "{{price.number}}",
                formula,
                "{{/lines}}",
            ],
        ])
    };
    for above in ["=SUM(B2:B2)", "7", "{{name}}"] {
        let rows = shares(above, "=B2/B1");
        let book = Book {
            rows: &rows,
            ..Book::default()
        };
        let made = formulas(&fill(&book, 2), "xl/s1.xml");
        assert_eq!(made[made.len() - 2..], ["C2=B2/B1", "C3=B3/B1"]);
    }
    // Of a text nobody can tell: the head of the column, or the line before?
    for (formula, place) in [("=IF(A2=A1,1,2)", "A1"), ("=SUM(A1:A2)", "A1:A2")] {
        let rows = shares("7", formula);
        let book = Book {
            rows: &rows,
            ..Book::default()
        };
        let template = Template::open(&file(&book), &TemplateOptions::default()).unwrap();
        let problems: Vec<String> = template
            .problems()
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(problems, [format!("unclear: {place} in My data!C2")]);
    }
}

/// A value behind a size is not a part of it, and `&` in a value is one that is printed.
#[test]
fn what_is_printed_around_the_pages_stays_what_it_is() {
    let footer = |text: &str| {
        let tail = format!("<headerFooter><oddFooter>{text}</oddFooter></headerFooter>");
        let book = Book {
            tail: &tail,
            rows: &cells(&[&["x"]]),
            ..Book::default()
        };
        let template = Template::open(&file(&book), &TemplateOptions::default()).unwrap();
        let mut data = Record::new();
        data.set("year", "2026").set("name", "B&B");
        let out = template.fill(&data, Vec::new()).unwrap();
        let sheet = part(&out, "xl/s1.xml");
        let (_, rest) = sheet.split_once("<oddFooter>").unwrap();
        rest.split_once("</oddFooter>").unwrap().0.to_owned()
    };
    assert_eq!(footer("&amp;C&amp;8{{year}}"), "&amp;C&amp;8 2026");
    assert_eq!(
        footer("&amp;C&amp;8{{name}} {{year}}"),
        "&amp;C&amp;8B&amp;&amp;B 2026"
    );
    assert_eq!(footer("&amp;P/{{year}}"), "&amp;P/2026");
}

/// A value may be a formula with what it comes to; what a cell of a template has no room for is refused.
#[test]
fn a_value_brings_its_formula() {
    let rows = cells(&[&["{{f.number}}", "{{t.number}}"]]);
    let template = Template::open(
        &file(&Book {
            rows: &rows,
            ..Book::default()
        }),
        &TemplateOptions::default(),
    )
    .unwrap();
    let (five, text) = (Value::Int(5), Value::Text("a<b"));
    let mut data = Record::new();
    data.set(
        "f",
        Data::Value("5".into(), Value::Formula("=IFS(TRUE,2+3)", &five)),
    );
    data.set(
        "t",
        Data::Value("x".into(), Value::Formula("\"a<b\"", &text)),
    );
    let sheet = part(&template.fill(&data, Vec::new()).unwrap(), "xl/s1.xml");
    assert!(
        sheet.contains("<c r=\"A1\" s=\"1\"><f>_xlfn.IFS(TRUE,2+3)</f><v>5</v></c>"),
        "{sheet}"
    );
    assert!(
        sheet.contains("t=\"str\"><f>\"a&lt;b\"</f><v>a&lt;b</v></c>"),
        "{sheet}"
    );
    data.set(
        "t",
        Data::Value("x".into(), Value::Link("x", "https://example.com")),
    );
    assert_eq!(
        template.fill(&data, Vec::new()).unwrap_err().to_string(),
        "bad_data: {{t.number}}"
    );
}

/// What is wrong in a list says in which of its rows; nothing where a picture could be is nothing.
#[test]
fn bad_data_is_found() {
    let rows = cells(&[
        &["{{#groups}}{{#lines}}", "{{v}}", "{{/lines}}{{/groups}}"],
        &["{{image:photo}}"],
    ]);
    let template = Template::open(
        &file(&Book {
            rows: &rows,
            ..Book::default()
        }),
        &TemplateOptions::default(),
    )
    .unwrap();
    assert_eq!(template.problems(), []);
    let mut groups = List::new(["lines"]);
    for bad in [false, true] {
        let mut lines = List::new(["v"]);
        lines.push(["x"]);
        lines.push([if bad {
            Data::List(List::new(["y"]))
        } else {
            "x".into()
        }]);
        groups.push([lines]);
    }
    let mut data = Record::new();
    data.set("photo", "").set("groups", groups);
    let e = template.fill(&data, Vec::new()).unwrap_err().to_string();
    assert_eq!(e, "bad_data: {{v}} in row 2, 2");
    data.set("groups", List::new(["lines"]));
    template.fill(&data, Vec::new()).unwrap();
}

/// Whoever puts both marks of a list into one cell with nothing between them means its row.
#[test]
fn a_list_of_nothing_in_a_cell_is_a_mistake() {
    let rows = cells(&[
        &["{{#lines}} {{/lines}}", "{{item}}"],
        &["{{#lines}}{{item}}, {{/lines}}"],
    ]);
    let template = Template::open(
        &file(&Book {
            rows: &rows,
            ..Book::default()
        }),
        &TemplateOptions::default(),
    )
    .unwrap();
    let problems: Vec<String> = template
        .problems()
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(problems, ["crossed: {{#lines}} in My data!A1"]);
}
