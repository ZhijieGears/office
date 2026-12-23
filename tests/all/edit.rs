use jiff::civil::date;
use office::{Align, Border, Edit, Style, Value};

use crate::common::{bare, book, data, has, open, part, read, zip};

const MOST: u64 = 1 << 28;

fn edited(file: Vec<u8>, changes: impl FnOnce(&mut Edit)) -> Vec<u8> {
    let mut edit = Edit::open(file, MOST).unwrap();
    changes(&mut edit);
    edit.save(Vec::new()).unwrap()
}

/// The text between two others in a part.
fn between<'t>(text: &'t str, from: &str, to: &str) -> &'t str {
    let text = text
        .split_once(from)
        .unwrap_or_else(|| panic!("no {from}"))
        .1;
    text.split_once(to).unwrap().0
}

#[test]
fn cells_change_and_all_else_stays() {
    let before = data("xlsx/openpyxl.xlsx");
    let after = edited(before.clone(), |e| {
        let sheet = e.sheets().next().unwrap().to_owned();
        e.set(&sheet, 2, 2, Value::Money(99_950, "EUR")).unwrap();
        e.set(&sheet, 3, 3, Value::Date(date(2026, 12, 24)))
            .unwrap();
        e.set(&sheet, 3, 0, Value::Text("<new> & old ")).unwrap();
        e.set(&sheet, 2, 5, Value::Empty).unwrap();
        e.set(&sheet, 7, 1, Value::Formula("C2*2", &Value::Int(1999)))
            .unwrap();
    });
    let old = read(before.clone(), &bare()).unwrap();
    let new = read(after.clone(), &bare()).unwrap();
    assert_eq!(old[0], new[0]);
    assert_eq!(
        new[1..],
        [
            "2: '00123 | 'Müller & Söhne | 999.5 | 2026-03-05 | 2026-03-05T08:30:00 | - | 0.125",
            "3: '<new> & old  | '  spaces   | 0.3 | 2026-12-24 | - | false",
            "7: - | 1999",
        ]
    );
    assert!(part(&after, "xl/workbook.xml").contains("fullCalcOnLoad=\"1\""));
    if let Ok(folder) = std::env::var("OFFICE_SAMPLES") {
        std::fs::write(format!("{folder}/edited.xlsx"), &after).unwrap();
    }
    // Nothing asked for, nothing changed.
    let same = edited(before.clone(), |_| {});
    let names = [
        "xl/workbook.xml",
        "xl/styles.xml",
        "xl/worksheets/sheet1.xml",
        "[Content_Types].xml",
    ];
    for name in names {
        assert_eq!(part(&same, name), part(&before, name), "{name}");
    }
}

#[test]
fn what_is_wrong_can_be_shown_where_it_is() {
    let red = Style {
        fill: Some(0xFF_C7CE),
        color: Some(0x9C_0006),
        bold: true,
        border: Some(Border::Around),
        align: Some(Align::Center),
        format: Some("0.000".into()),
        ..Style::default()
    };
    let before = data("xlsx/openpyxl.xlsx");
    let after = edited(before, |e| {
        let sheet = e.sheets().next().unwrap().to_owned();
        e.mark(
            &sheet,
            2,
            2,
            &red,
            Some("too dear:\nat most 1000 & no more"),
        )
        .unwrap();
        e.mark(&sheet, 2, 6, &red, None).unwrap();
        e.mark(&sheet, 9, 9, &red, Some("missing")).unwrap();
        e.set(
            &sheet,
            3,
            1,
            Value::Styled(&Value::Noted(&Value::Text("x"), "third"), &red),
        )
        .unwrap();
    });
    let sheet = part(&after, "xl/worksheets/sheet1.xml");
    assert_eq!(sheet.matches("legacyDrawing").count(), 1);
    assert!(
        part(&after, "xl/edited0-0-comments.xml").contains("too dear:\nat most 1000 &amp; no more")
    );
    let shapes = part(&after, "xl/drawings/edited0-0.vml");
    assert_eq!(shapes.matches("ObjectType=\"Note\"").count(), 3);
    let mut reader = open(after.clone(), &bare()).unwrap();
    reader.next().unwrap();
    let row = reader.next().unwrap().unwrap();
    assert_eq!(
        (row.get(2).text(), row.format(2)),
        ("1234.5".into(), "0.000")
    );
    assert_eq!(
        (row.get(6).text(), row.format(6)),
        ("0.125".into(), "0.000")
    );
    // Once more, on what was made: the notes go into the parts that are there.
    let again = edited(after.clone(), |e| {
        let sheet = e.sheets().next().unwrap().to_owned();
        e.mark(&sheet, 2, 2, &Style::default(), Some("another"))
            .unwrap();
        e.mark(&sheet, 4, 0, &Style::default(), Some("fourth"))
            .unwrap();
    });
    let notes = part(&again, "xl/edited0-0-comments.xml");
    assert!(!notes.contains("too dear") && notes.contains("another") && notes.contains("fourth"));
    assert!(!has(&again, "xl/edited1-0-comments.xml"));
    let shapes = part(&again, "xl/drawings/edited0-0.vml");
    assert_eq!(shapes.matches("ObjectType=\"Note\"").count(), 4);
    assert_eq!(part(&again, "xl/styles.xml"), part(&after, "xl/styles.xml"));
    if let Ok(folder) = std::env::var("OFFICE_SAMPLES") {
        std::fs::write(format!("{folder}/marked.xlsx"), &again).unwrap();
    }
}

#[test]
fn formulas_that_shared_the_one_that_is_gone_keep_theirs() {
    let rows = r#"<row r="2" spans="1:2"><c r="B2"><f t="shared" ref="B2:B4" si="0">A2*$A$1&amp;""</f><v>1</v></c></row><row r="3"><c r="B3" s="0"><f t="shared" si="0"/><v>2</v></c><c><v>5</v></c></row><row><c/><c><f t="shared" si="0"></f><v>3</v></c></row><row r="9"><c r="A9"><f t="array" ref="A9:A10">B1:B2</f><v>1</v></c></row>"#;
    let after = edited(book(rows, ""), |e| {
        e.set("S", 2, 1, Value::Int(7)).unwrap();
        e.set("s", 4, 0, Value::Bool(true)).unwrap();
    });
    let sheet = part(&after, "xl/s.xml");
    assert_eq!(
        between(&sheet, "<sheetData>", "<row r=\"9\""),
        "<row r=\"2\"><c r=\"B2\"><v>7</v></c></row><row r=\"3\"><c r=\"B3\" s=\"0\"><f>A3*$A$1&amp;&quot;&quot;</f><v>2</v></c><c r=\"C3\"><v>5</v></c></row><row r=\"4\"><c r=\"A4\" t=\"b\"><v>1</v></c><c r=\"B4\"><f>A4*$A$1&amp;&quot;&quot;</f><v>3</v></c></row>"
    );
    // Any cell of an array is refused at once, and nothing else is lost.
    let mut edit = Edit::open(book(rows, ""), MOST).unwrap();
    edit.set("S", 1, 0, Value::Int(4)).unwrap();
    for row in [9, 10] {
        let e = edit.set("S", row, 0, Value::Int(1)).unwrap_err();
        assert_eq!(
            e.to_string(),
            format!("bad_value: array in row {row}, column 0")
        );
    }
    let after = part(&edit.save(Vec::new()).unwrap(), "xl/s.xml");
    assert!(after.contains("<c r=\"A1\"><v>4</v></c>"), "{after}");
}

#[test]
fn what_nobody_would_see_or_excel_would_call_broken_is_refused() {
    let table = r#"<table ref="A1:B3"/>"#;
    let sheet = r#"<worksheet><dimension ref="A1:B3"/><sheetData/><mergeCells><mergeCell ref="D1:E2"/></mergeCells></worksheet>"#;
    let related = r#"<Relationships><Relationship Id="t" Type="http://x/table" Target="t.xml"/></Relationships>"#;
    let workbook =
        r#"<workbook><sheets><sheet name="S" sheetId="1" r:id="a"/></sheets></workbook>"#;
    let sheets = r#"<Relationships><Relationship Id="a" Type="http://x/worksheet" Target="s.xml"/></Relationships>"#;
    let file = zip(&[
        ("[Content_Types].xml", crate::common::TYPES.as_bytes()),
        ("_rels/.rels", crate::common::ROOT.as_bytes()),
        ("xl/workbook.xml", workbook.as_bytes()),
        ("xl/_rels/workbook.xml.rels", sheets.as_bytes()),
        ("xl/s.xml", sheet.as_bytes()),
        ("xl/_rels/s.xml.rels", related.as_bytes()),
        ("xl/t.xml", table.as_bytes()),
    ]);
    let mut edit = Edit::open(file, MOST).unwrap();
    let mut code = |row, column, value| edit.set("S", row, column, value).unwrap_err().to_string();
    assert_eq!(
        code(1, 1, Value::Text("x")),
        "bad_value: header in row 1, column 1"
    );
    assert_eq!(
        code(2, 4, Value::Text("x")),
        "bad_value: covered in row 2, column 4"
    );
    assert_eq!(
        code(5, 0, Value::Number("1,5")),
        "bad_value: number in row 5, column 0"
    );
    assert_eq!(
        code(5, 0, Value::Picture(b"")),
        "bad_value: picture in row 5, column 0"
    );
    assert_eq!(
        code(0, 0, Value::Int(1)),
        "bad_value: columns in row 0, column 0"
    );
    assert_eq!(
        edit.set("T", 1, 0, Value::Int(1)).unwrap_err().code(),
        "no_sheet"
    );
    edit.set("S", 1, 3, Value::Int(1)).unwrap();
    edit.set("S", 12, 27, Value::Int(2)).unwrap();
    let after = edit.save(Vec::new()).unwrap();
    let sheet = part(&after, "xl/s.xml");
    assert!(sheet.starts_with(r#"<worksheet><dimension ref="A1:AB12"/><sheetData><row r="1"><c r="D1"><v>1</v></c></row><row r="12"><c r="AB12"><v>2</v></c></row></sheetData><mergeCells>"#), "{sheet}");
    assert_eq!(
        Edit::open(data("kinds/a.docx"), MOST)
            .unwrap_err()
            .to_string(),
        "wrong_kind: Docx"
    );
    assert_eq!(
        Edit::open(data("xlsx/openpyxl.xlsx"), 100)
            .unwrap_err()
            .to_string(),
        "too_large: unpacked"
    );
}

/// A workbook without looks, and without a word on what parts with relations are.
#[test]
fn a_bare_workbook_gets_what_it_lacks() {
    let red = Style {
        fill: Some(0xFF_0000),
        ..Style::default()
    };
    let bare_types = crate::common::TYPES.replace("Extension=\"rels\"", "Extension=\"bin\"");
    let book = book("<row r=\"1\"><c r=\"A1\"><v>1</v></c></row>", "");
    let names = [
        "_rels/.rels",
        "xl/workbook.xml",
        "xl/_rels/workbook.xml.rels",
        "xl/s.xml",
        "xl/t.xml",
    ];
    let parts: Vec<(&str, String)> = names.iter().map(|n| (*n, part(&book, n))).collect();
    let mut all = vec![("[Content_Types].xml", bare_types.as_bytes())];
    all.extend(parts.iter().map(|(n, b)| (*n, b.as_bytes())));
    let after = edited(zip(&all), |e| {
        e.mark("S", 1, 0, &red, Some("why?")).unwrap();
        e.set("S", 1, 1, Value::Date(date(2026, 1, 2))).unwrap();
    });
    assert_eq!(read(after.clone(), &bare()).unwrap(), ["1: 1 | 2026-01-02"]);
    let types = part(&after, "[Content_Types].xml");
    assert!(types.contains("Extension=\"rels\"") && types.contains("Extension=\"vml\""));
    assert!(part(&after, "xl/styles.xml").contains("FFFF0000"));
    assert!(part(&after, "xl/_rels/workbook.xml.rels").contains("/xl/styles.xml"));
}

/// A cell that was not there looks as its row does, else as its column.
#[test]
fn a_new_cell_looks_like_those_around_it() {
    let sheet = r#"<cols><col min="2" max="3" style="1"/><col min="5" max="5"/></cols><sheetData><row r="2" s="2" customFormat="1"><c r="A2"/></row><row r="3" s="2"/></sheetData>"#;
    let after = edited(crate::common::sheet(sheet), |e| {
        for (row, column) in [(1, 1), (1, 3), (2, 1), (2, 4), (3, 2), (4, 4)] {
            e.set("S", row, column, Value::Int(1)).unwrap();
        }
    });
    let sheet = part(&after, "xl/s.xml");
    let cells: Vec<&str> = sheet
        .split("<c ")
        .skip(1)
        .map(|c| c.split_once('>').unwrap().0)
        .collect();
    assert_eq!(
        cells,
        [
            "r=\"B1\" s=\"1\"",
            "r=\"D1\"",
            "r=\"A2\"/",
            "r=\"B2\" s=\"2\"",
            "r=\"E2\" s=\"2\"",
            "r=\"C3\" s=\"1\"",
            "r=\"E4\""
        ]
    );
}

#[test]
fn a_cell_leads_where_it_is_told() {
    let there = r#"<sheetData/><mergeCells/><hyperlinks><hyperlink ref="A1" location="S!B2"/><hyperlink ref="A2:B3" location="S!B2"/></hyperlinks><pageMargins/><legacyDrawing xmlns:r="r" r:id="q"/>"#;
    for sheet in [
        there,
        "<sheetData/><mergeCells/><pageMargins/>",
        "<sheetData/>",
    ] {
        let after = edited(crate::common::sheet(sheet), |e| {
            for (row, to) in [
                (1, "https://example.com/?a=1&b=\"2\""),
                (2, "mailto:a@b"),
                (3, "HTTPS://example.com"),
            ] {
                e.set("S", row, 0, Value::Link("x", to)).unwrap();
            }
            for to in [
                "javascript:alert(1)",
                "S!A1",
                &format!("https://{}", "x".repeat(2079)),
            ] {
                let e = e.set("S", 9, 0, Value::Link("x", to)).unwrap_err();
                assert_eq!(e.to_string(), "bad_value: link in row 9, column 0");
            }
        });
        let text = part(&after, "xl/s.xml");
        let links = between(&text, "<hyperlinks>", "</hyperlinks>");
        assert_eq!(links.matches("ref=\"A1\"").count(), 1, "{text}");
        assert_eq!(links.contains("A2:B3"), sheet == there);
        assert_eq!(links.matches(" r:id=").count(), 3, "{text}");
        // In the place a sheet has for them.
        let behind = &text[text.find("</hyperlinks>").unwrap() + 13..];
        let before = &text[..text.find("<hyperlinks>").unwrap()];
        assert!(
            before.ends_with(if sheet.contains("merge") {
                "<mergeCells/>"
            } else {
                "</sheetData>"
            }),
            "{text}"
        );
        assert!(
            behind.starts_with(if sheet.contains("page") {
                "<pageMargins/>"
            } else {
                "</worksheet>"
            }),
            "{text}"
        );
        let lines = part(&after, "xl/_rels/s.xml.rels");
        assert!(
            lines.contains(
                "Target=\"https://example.com/?a=1&amp;b=&quot;2&quot;\" TargetMode=\"External\""
            ),
            "{lines}"
        );
        assert_eq!(lines.matches("/hyperlink\"").count(), 3);
    }
}

/// Elements of others stay as they are, and of several ways the one that is read is the one that changes.
#[test]
fn only_its_own_cells_change() {
    let main = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    let ways = "http://schemas.openxmlformats.org/markup-compatibility/2006";
    let sheet = format!(
        "<worksheet xmlns=\"{main}\" xmlns:f=\"urn:x\" xmlns:mc=\"{ways}\"><sheetData><row r=\"1\"><f:c r=\"A1\"><v>6</v></f:c><c r=\"A1\"><f:v>6</f:v><v>1</v></c><c r=\"C1\"/></row>\
         <mc:AlternateContent><mc:Choice Requires=\"f\"><row r=\"2\"><c r=\"A2\"><v>6</v></c></row></mc:Choice><mc:Fallback xmlns:g=\"urn:g\"><row r=\"2\"><c r=\"A2\"><v>2</v></c><c r=\"B2\" g:x=\"1\"/></row></mc:Fallback></mc:AlternateContent></sheetData></worksheet>"
    );
    let units =
        |text: &str| -> Vec<u8> { text.encode_utf16().flat_map(u16::to_le_bytes).collect() };
    for bytes in [
        sheet.clone().into_bytes(),
        units(&format!("\u{feff}{sheet}")),
    ] {
        let before = crate::common::parts(&bytes, b"<sst/>");
        assert_eq!(read(before.clone(), &bare()).unwrap(), ["1: 1", "2: 2"]);
        let after = edited(before, |e| {
            e.set("S", 1, 1, Value::Int(3)).unwrap();
            e.set("S", 2, 0, Value::Int(4)).unwrap();
        });
        assert_eq!(read(after.clone(), &bare()).unwrap(), ["1: 1 | 3", "2: 4"]);
        let text = part(&after, "xl/s.xml");
        assert!(
            text.contains("<f:c r=\"A1\"><v>6</v></f:c>") && text.contains("<f:v>6</f:v><v>1</v>"),
            "{text}"
        );
        assert!(
            !text.contains("Choice") && text.contains("<row r=\"2\" xmlns:g=\"urn:g\">"),
            "{text}"
        );
    }
}

/// Notes in more sheets than one: the kinds of new parts are said once.
#[test]
fn notes_in_two_sheets() {
    let mut w = office::Writer::workbook(Vec::new(), &office::WorkbookOptions::default()).unwrap();
    for name in ["A", "B"] {
        w.sheet(name, vec![office::Column::new("a")]).unwrap();
    }
    let after = edited(w.finish().unwrap(), |e| {
        for name in ["A", "B"] {
            e.mark(name, 1, 0, &Style::default(), Some("x")).unwrap();
        }
    });
    let types = part(&after, "[Content_Types].xml");
    assert_eq!(types.matches("Extension=\"vml\"").count(), 1, "{types}");
    assert_eq!(types.matches("comments+xml").count(), 2);
}

/// Rows are put in front of, between and behind those that are there, whichever of them say their number and whatever prefix they have.
#[test]
fn rows_go_where_they_belong() {
    let main = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    let cell = |n: u32| format!("<c><v>{n}</v></c>");
    let sheet = format!(
        "<?xml version=\"1.0\"?><worksheet xmlns=\"{main}\"><sheetData>\
         <row r=\"2\">{}</row><row>{}</row><g:row xmlns:g=\"{main}\" r=\"6\"><g:c r=\"A6\"><g:v>6</g:v></g:c></g:row>\
         <g:row xmlns:g=\"urn:x\" r=\"7\">{}</g:row><row r=\"8\"/><row r=\"9\">{}</row></sheetData></worksheet>",
        cell(2),
        cell(3),
        cell(7),
        cell(9)
    );
    let file = crate::common::parts(sheet.as_bytes(), b"<sst/>");
    let there = ["2: 2", "3: 3", "6: 6", "9: 9"];
    assert_eq!(read(file.clone(), &bare()).unwrap(), there);
    let after = |rows: &[u32]| {
        let file = edited(file.clone(), |e| {
            for row in rows {
                e.set("S", *row, 1, Value::Int(1)).unwrap();
            }
        });
        read(file, &bare()).unwrap()
    };
    let [two, three, six, nine] = there;
    let (one, five) = ("1: - | 1", "5: - | 1");
    assert_eq!(after(&[1]), [one, two, three, six, nine]);
    assert_eq!(after(&[5]), [two, three, five, six, nine]);
    assert_eq!(
        after(&[6, 8, 12]),
        [two, three, "6: 6 | 1", "8: - | 1", nine, "12: - | 1"]
    );
    assert_eq!(after(&[3, 9]), [two, "3: 3 | 1", six, "9: 9 | 1"]);
}

/// In a sheet whose rows stand in no order, or in one another, a new row has no place.
#[test]
fn rows_in_disorder_are_refused() {
    for rows in [
        "<row r=\"3\"/><row r=\"2\"/>",
        "<row r=\"3\"/><row r=\"3\"/>",
        "<row r=\"x\"/>",
        "<row r=\"1\"><c r=\"A1\"><row r=\"2\"/></c></row>",
    ] {
        let mut edit = Edit::open(book(rows, ""), MOST).unwrap();
        let mut done = Ok(());
        for row in 1..5 {
            done = done.and_then(|()| edit.set("S", row, 0, Value::Int(1)));
        }
        let done = done.and_then(|()| edit.save(Vec::new()).map(drop));
        assert_eq!(done.unwrap_err().to_string(), "damaged: xl/s.xml", "{rows}");
    }
}
