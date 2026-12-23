use office::{Header, Kind, Pick, ReadOptions, Source};

use crate::common::{bare, data, open, read, rows, zip};

/// The same table, given out by LibreOffice in both formats.
#[test]
fn old_and_open_formats_are_read_as_new_ones() {
    for (file, kind) in [("table.xls", Kind::Xls), ("table.ods", Kind::Ods)] {
        let mut reader = open(data(&format!("formats/{file}")), &ReadOptions::default()).unwrap();
        assert_eq!(reader.source(), Source::Workbook(kind));
        let sheets: Vec<_> = reader
            .sheets()
            .iter()
            .map(|s| (s.name.clone(), s.hidden))
            .collect();
        assert_eq!(
            sheets,
            [("Prices".to_owned(), false), ("Hidden".to_owned(), true)]
        );
        assert_eq!(
            reader.header(),
            ["Item", "Price", "From", "At", "Share", "Paid", "Note"]
        );
        assert_eq!(
            rows(&mut reader).unwrap(),
            [
                "2: 'Müller & Söhne 中文 | 12.5 | 2026-03-05 | 2026-03-05T08:30:00 | 0.125 | true | 'two\nlines",
                "3: '00123 | -0.1 | 1999-12-31 | 18:45:00 | 1 | false | '=1+1",
                "4: '00123x | 12.4 | !#DIV/0!",
                "6: 'merged | - | 7",
            ],
            "{file}"
        );
        let merged = reader.merged();
        assert_eq!(
            (merged[0].rows, merged[0].columns),
            ((6, 7), (0, 1)),
            "{file}"
        );
        assert!(
            reader.is_column_hidden(5) && !reader.is_column_hidden(4),
            "{file}"
        );
        reader
            .sheet(&Pick::Name("hidden".into()), Header::None)
            .unwrap();
        assert_eq!(
            rows(&mut reader).unwrap(),
            [format!("2: - | '{}", "x".repeat(300))]
        );
        reader.sheet(&Pick::At(0), Header::First).unwrap();
        reader.next().unwrap();
        assert!(reader.next().unwrap().unwrap().is_hidden(), "{file}");
        let options = ReadOptions {
            repeat_merged: true,
            formulas: true,
            ..bare()
        };
        let mut reader = open(data(&format!("formats/{file}")), &options).unwrap();
        let mut last = String::new();
        while let Some(row) = reader.next().unwrap() {
            if row.number() == 4 && kind == Kind::Ods {
                assert_eq!(row.formula(1), Some("SUM(B2:B3)"));
            }
            last = format!("{} {}", row.number(), row.get(1).text());
        }
        // A row with nothing of its own is there in one format and left out in the other.
        assert!(
            ["6 merged", "7 merged"].contains(&last.as_str()),
            "{file} {last}"
        );
    }
}

/// A record of a binary workbook: its number, and what is in it.
fn record(kind: u32, inside: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut number = |mut n: u32| {
        while n > 0x7F {
            out.push((n & 0x7F) as u8 | 0x80);
            n >>= 7;
        }
        out.push(n as u8);
    };
    number(kind);
    number(inside.len() as u32);
    out.extend(inside);
    out
}

fn wide(text: &str) -> Vec<u8> {
    let units: Vec<u16> = text.encode_utf16().collect();
    let mut out = (units.len() as u32).to_le_bytes().to_vec();
    out.extend(units.iter().flat_map(|u| u.to_le_bytes()));
    out
}

fn words(all: &[u32]) -> Vec<u8> {
    all.iter().flat_map(|n| n.to_le_bytes()).collect()
}

/// Put together by the numbers in [MS-XLSB].
#[test]
fn a_binary_workbook_is_read() {
    let types = r#"<Types><Default Extension="bin" ContentType="application/vnd.ms-excel.sheet.binary.macroEnabled.main"/></Types>"#;
    let root = r#"<Relationships><Relationship Id="r" Type="http://x/officeDocument" Target="xl/workbook.bin"/></Relationships>"#;
    let relations = r#"<Relationships><Relationship Id="a" Type="http://x/worksheet" Target="s.bin"/><Relationship Id="t" Type="http://x/sharedStrings" Target="t.bin"/><Relationship Id="s" Type="http://x/styles" Target="y.bin"/></Relationships>"#;
    let sheet = |hidden: u32| [words(&[hidden, 1]), wide("a"), wide("Übersicht")].concat();
    let workbook = [record(153, &[0; 12]), record(156, &sheet(0))].concat();
    let texts = [
        record(159, &words(&[1, 1])),
        record(19, &[&[0], wide("Bolt 中").as_slice()].concat()),
    ]
    .concat();
    let look = |format: u16| [&[0, 0], format.to_le_bytes().as_slice(), &[0; 12]].concat();
    let styles = [
        record(44, &[&[164, 0], wide("yyyy-mm-dd").as_slice()].concat()),
        record(617, &words(&[3])),
        record(47, &look(0)),
        record(47, &look(164)),
        record(47, &look(10)),
        record(618, &[]),
    ]
    .concat();
    let row = |n: u32, hidden: bool| {
        [
            words(&[n, 0]).as_slice(),
            &[0, 0, 0, u8::from(hidden) * 16, 0, 0, 0, 0, 0],
        ]
        .concat()
    };
    let cell = |column: u32, style: u32, inside: &[u8]| {
        [words(&[column, style]).as_slice(), inside].concat()
    };
    let rk = |n: i32| ((n << 2) as u32 | 2).to_le_bytes();
    let cells = [
        record(60, &[words(&[4, 5, 0, 0]).as_slice(), &[1, 0]].concat()),
        record(145, &[]),
        record(0, &row(0, false)),
        record(7, &cell(0, 0, &[0; 4])),
        record(2, &cell(1, 0, &rk(1250))),
        record(2, &cell(2, 0, &((1250 << 2) as u32 | 3).to_le_bytes())),
        record(5, &cell(3, 1, &46_086_f64.to_le_bytes())),
        record(0, &row(1, true)),
        record(0, &row(4, true)),
        record(6, &cell(0, 0, &wide("own"))),
        record(4, &cell(1, 0, &[1])),
        record(3, &cell(2, 0, &[0x2A])),
        record(9, &cell(3, 2, &0.5_f64.to_le_bytes())),
        record(1, &cell(9, 0, &[])),
        record(146, &[]),
        record(176, &words(&[4, 5, 0, 0])),
    ]
    .concat();
    let file = zip(&[
        ("[Content_Types].xml", types.as_bytes()),
        ("_rels/.rels", root.as_bytes()),
        ("xl/workbook.bin", &workbook),
        ("xl/_rels/workbook.bin.rels", relations.as_bytes()),
        ("xl/s.bin", &cells),
        ("xl/t.bin", &texts),
        ("xl/y.bin", &styles),
    ]);
    let mut reader = open(file.clone(), &bare()).unwrap();
    assert_eq!(
        (reader.source(), reader.sheets()[0].name.as_str()),
        (Source::Workbook(Kind::Xlsb), "Übersicht")
    );
    assert_eq!(
        rows(&mut reader).unwrap(),
        [
            "1: 'Bolt 中 | 1250 | 12.5 | 2026-03-05",
            "5: 'own | true | !#N/A | 0.5"
        ]
    );
    assert_eq!(
        (reader.merged()[0].rows, reader.merged()[0].columns),
        ((5, 6), (0, 0))
    );
    assert!(reader.is_column_hidden(4));
    reader.sheet(&Pick::First, Header::First).unwrap();
    let row = reader.next().unwrap().unwrap();
    assert_eq!((row.is_hidden(), row.format(3)), (true, "0.00%"));
}

#[test]
fn a_web_page_that_calls_itself_a_workbook_is_read() {
    let page = "\n<html xmlns:x=\"urn:schemas-microsoft-com:office:excel\"><head><meta charset=windows-1252><style>td { x }</style><title>t</title></head><body>no table<table border=1><tr><th colspan=2>Name<th rowspan='2'>Sum\n\n of all</tr>
        <tr><td>K\u{F6}ln &amp; Bonn<br>Au&szlig;en</td><td x:num=\"1234.5\">1.234,50 &euro;</td></tr><tr style='display: none'><td>&nbsp;<td>007&#65;</table><table><tr><td>second <table><tr><td>in</td></tr></table></td></tr></table>";
    let file: Vec<u8> = page.chars().map(|c| c as u8).collect();
    let mut reader = open(file, &bare()).unwrap();
    assert_eq!(reader.source(), Source::Workbook(Kind::Html));
    let first = reader.next().unwrap().unwrap();
    assert_eq!(
        (first.get(0).text(), first.get(2).text()),
        ("Name".into(), "Sum of all".into())
    );
    reader.sheet(&Pick::First, Header::First).unwrap();
    assert_eq!(
        rows(&mut reader).unwrap(),
        ["2: 'Köln & Bonn\nAußen | 1234.5", "3: - | '007A"]
    );
    assert_eq!(reader.merged().len(), 2);
    reader
        .sheet(&Pick::Name("table 2".into()), Header::None)
        .unwrap();
    assert_eq!(rows(&mut reader).unwrap(), ["1: 'second\nin"]);
}

#[test]
fn the_xml_of_excel_2003_is_read() {
    let file = r#"<?xml version="1.0"?><?mso-application progid="Excel.Sheet"?>
<Workbook xmlns="urn:schemas-microsoft-com:office:spreadsheet" xmlns:ss="urn:schemas-microsoft-com:office:spreadsheet"><Worksheet ss:Name="Orders"><Table><Row><Cell><Data ss:Type="String">Item</Data></Cell><Cell ss:Index="3"><Data ss:Type="String">Due</Data></Cell></Row>
<Row ss:Index="4" ss:Hidden="1"><Cell ss:MergeAcross="1"><Data ss:Type="String">a &lt;b&gt;</Data></Cell><Cell><Data ss:Type="DateTime">2026-03-05T00:00:00.000</Data></Cell><Cell><Data ss:Type="Number">1.5</Data></Cell><Cell><Data ss:Type="Boolean">1</Data></Cell><Cell><Data ss:Type="Error">#N/A</Data></Cell></Row></Table></Worksheet></Workbook>"#;
    let mut reader = open(file.into(), &ReadOptions::default()).unwrap();
    assert_eq!(reader.source(), Source::Workbook(Kind::SpreadsheetXml));
    assert_eq!(reader.header(), ["Item", "", "Due"]);
    assert_eq!(
        rows(&mut reader).unwrap(),
        ["4: 'a <b> | - | 2026-03-05 | 1.5 | true | !#N/A"]
    );
    assert_eq!(reader.merged()[0].columns, (0, 1));
}

/// A note in a cell has a `Data` too; what is known of a sheet beside its rows stands behind them.
#[test]
fn notes_and_hidden_sheets_of_excel_2003_are_told_apart() {
    let file = r#"<?xml version="1.0"?><Workbook xmlns="urn:schemas-microsoft-com:office:spreadsheet" xmlns:ss="urn:schemas-microsoft-com:office:spreadsheet"><Worksheet ss:Name="Kept"><Table><Row><Cell><Data ss:Type="String">secret</Data></Cell></Row></Table><WorksheetOptions xmlns="urn:schemas-microsoft-com:office:excel"><Visible>SheetHidden</Visible></WorksheetOptions></Worksheet><Worksheet ss:Name="Seen"><Table><Row><Cell><Data ss:Type="String">Price</Data><Comment ss:Author="x"><ss:Data xmlns="http://www.w3.org/TR/REC-html40"><B>x:</B> why?</ss:Data></Comment></Cell></Row><Row><Cell><Data ss:Type="Number">5</Data><Comment><ss:Data>doubtful</ss:Data></Comment></Cell></Row></Table></Worksheet></Workbook>"#;
    let mut reader = open(file.into(), &ReadOptions::default()).unwrap();
    let hidden: Vec<bool> = reader.sheets().iter().map(|s| s.hidden).collect();
    assert_eq!(hidden, [true, false]);
    assert_eq!(reader.header(), ["Price"]);
    assert_eq!(rows(&mut reader).unwrap(), ["2: 5"]);
    let cut = file.replace("</Table></Worksheet></Workbook>", "");
    assert_eq!(
        open(cut.into(), &ReadOptions::default())
            .unwrap_err()
            .code(),
        "damaged"
    );
}

/// Old programs write what is in a workbook without the file system around it.
#[test]
fn a_bare_old_workbook_is_read() {
    let record = |kind: u16, inside: &[u8]| {
        [
            &kind.to_le_bytes()[..],
            &(inside.len() as u16).to_le_bytes(),
            inside,
        ]
        .concat()
    };
    let begin = |kind: u8| record(0x809, &[0, 5, kind, 0, 0, 0, 0, 0]);
    let globals = |start: u32| {
        [
            begin(5),
            record(0x42, &1251_u16.to_le_bytes()),
            record(
                0x85,
                &[
                    &start.to_le_bytes()[..],
                    &[0, 0, 5],
                    &[0xCB, 0xE8, 0xF1, 0xF2, 0x31],
                ]
                .concat(),
            ),
            record(0x0A, &[]),
        ]
        .concat()
    };
    let start = globals(0).len() as u32;
    let sheet = [
        begin(0x10),
        // Cells in any order.
        record(
            0x204,
            &[&[1, 0, 1, 0, 0, 0, 2, 0][..], &[0xC4, 0xE0]].concat(),
        ),
        record(
            0x203,
            &[&[0, 0, 0, 0, 0, 0][..], &2.5_f64.to_le_bytes()].concat(),
        ),
        record(
            0xBD,
            &[
                &[1, 0, 2, 0][..],
                &[0, 0],
                &((7 << 2) | 2_u32).to_le_bytes(),
                &[0, 0],
                &((8 << 2) | 2_u32).to_le_bytes(),
                &[3, 0],
            ]
            .concat(),
        ),
        record(0x0A, &[]),
    ]
    .concat();
    let file = [globals(start), sheet].concat();
    let mut reader = open(file.clone(), &bare()).unwrap();
    assert_eq!(reader.sheets()[0].name, "Лист1");
    assert_eq!(rows(&mut reader).unwrap(), ["1: 2.5", "2: - | 'Да | 7 | 8"]);
    assert_eq!(
        read(file[..30].to_vec(), &bare()).unwrap_err(),
        "damaged: Workbook"
    );
}
