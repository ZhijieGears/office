use office::{Header, Limits, Pick, ReadOptions};

use crate::common::{ROOT, TYPES, bare, book, data, open, read, rows, zip};

/// Written by hand part by part, with one of each: the values are what was put in.
#[test]
fn every_sort_of_cell_is_read() {
    let mut reader = open(data("xlsx/everything.xlsx"), &bare()).unwrap();
    let sheets: Vec<_> = reader
        .sheets()
        .iter()
        .map(|s| (s.name.as_str(), s.hidden))
        .collect();
    assert_eq!(sheets, [("Data", false), ("Secret", true), ("Deep", true)]);
    let got = rows(&mut reader).unwrap();
    assert_eq!(
        got,
        [
            "1: 'Name | 'Amount | 'Rich text",
            "2: 'inline | 0.1 | 0.01 | true | !#DIV/0!",
            "3: 3 | 0.2",
            "4: - | 0.4 | 'hi",
            "5: - | 0.8 | - | 6",
            "6: 2023-03-15 | 2023-03-15T12:00:00 | 18:00:00 | 12.5 | - | 1234.5",
            "8: 8",
        ]
    );
    let merged = reader.merged();
    assert_eq!(merged.len(), 2);
    assert_eq!((merged[1].rows, merged[1].columns), ((8, 8), (0, 2)));
    reader
        .sheet(&Pick::Name("secret".into()), Header::None)
        .unwrap();
    assert_eq!(rows(&mut reader).unwrap(), ["1: 7"]);
    assert_eq!(reader.current(), 1);
    reader.sheet(&Pick::At(0), Header::At(2)).unwrap();
    assert_eq!(reader.header()[..2], ["inline", "0.1"]);
    assert!(reader.next().unwrap().unwrap().is_hidden());
    assert!(
        reader
            .sheet(&Pick::Name("Chart".into()), Header::None)
            .is_err()
    );
}

#[test]
fn what_other_programs_write_is_read() {
    for file in ["xlsx/openpyxl.xlsx", "xlsx/libreoffice.xlsx"] {
        let mut reader = open(data(file), &ReadOptions::default()).unwrap();
        assert_eq!(
            reader.header(),
            ["编号", "Customer", "Total", "Day", "At", "Paid", "Share"],
            "{file}"
        );
        let row = reader.next().unwrap().unwrap();
        assert_eq!((row.format(6), row.number()), ("0.0%", 2), "{file}");
        reader.sheet(&Pick::First, Header::First).unwrap();
        let got = rows(&mut reader).unwrap();
        // The formula behind the last column was never reckoned by openpyxl.
        let reckoned = if file.contains("libre") {
            " | 2469"
        } else {
            ""
        };
        assert_eq!(
            got,
            [
                format!(
                    "2: '00123 | 'Müller & Söhne | 1234.5 | 2026-03-05 | 2026-03-05T08:30:00 | true | 0.125{reckoned}"
                ),
                "3: '=1+1 as text | '  spaces   | 0.3 | - | - | false".to_owned(),
            ],
            "{file}"
        );
    }
    assert_eq!(
        read(data("xlsx/from-1904.xlsx"), &bare()).unwrap(),
        ["1: 1904-01-01"]
    );
    let got = read(data("xlsx/no-references.xlsx"), &bare()).unwrap();
    assert_eq!(got.len(), 2, "{got:?}");
}

#[test]
fn xml_is_read_as_xml_is_meant() {
    let rows = r#"<!-- a > b --><x:row r="3" xmlns:x="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><x:c r='B3' t="inlineStr"><x:is><x:t>a<![CDATA[<b>&]]>c</x:t><x:rPh><x:t>no</x:t></x:rPh></x:is></x:c><x:c t="s"
      s="0"><x:v>1</x:v></x:c><x:c r="AA3" q=">"><x:f>"</x:f><x:v>1e2</x:v></x:c><x:c t="str"><x:v></x:v></x:c></x:row><row r="4" ht="3"/><row><c t="d"><v>2026-03-05T10:00:00Z</v></c><c t="d"><v>2026-03-05</v></c></row>"#;
    let texts = r#"<si/><si><r><t>on</t></r><r><t xml:space="preserve">e &#x4e2d;_x000A_</t></r><rPh sb="0"><t>x</t></rPh></si>"#;
    let got = read(book(rows, texts), &bare()).unwrap();
    assert_eq!(
        got[0],
        format!("3: - | 'a<b>&c | 'one 中\n{} | 100", " | -".repeat(23))
    );
    assert_eq!(got[1], "5: 2026-03-05T10:00:00 | 2026-03-05");
}

#[test]
fn a_header_is_found_or_missed() {
    let table = "<row r=\"2\"><c t=\"str\"><v> Report </v></c></row><row r=\"4\"><c t=\"str\"><v>a</v></c><c/><c t=\"str\"><v>b</v></c></row><row r=\"5\"><c><v>1</v></c></row>";
    let at = |header| {
        let options = ReadOptions {
            header,
            ..ReadOptions::default()
        };
        open(book(table, ""), &options)
            .map(|r| r.header().to_vec())
            .map_err(|e| e.code())
    };
    assert_eq!(at(Header::First).unwrap(), ["Report"]);
    assert_eq!(at(Header::At(4)).unwrap(), ["a", "", "b"]);
    assert_eq!(at(Header::At(3)), Err("no_header"));
    assert_eq!(at(Header::At(9)), Err("no_header"));
    assert!(at(Header::None).unwrap().is_empty());
}

#[test]
fn a_workbook_that_is_not_right_is_refused() {
    let code = |file: Vec<u8>| read(file, &bare()).unwrap_err();
    assert_eq!(code(data("kinds/a.docx")), "wrong_kind: Docx");
    #[cfg(not(feature = "formats"))]
    assert_eq!(code(data("kinds/a.xls")), "wrong_kind: Xls");
    #[cfg(not(feature = "formats"))]
    assert_eq!(
        code(b"\n<HTML><table><tr><td>1".to_vec()),
        "wrong_kind: Html"
    );
    assert_eq!(code(b"%PDF-1.7 ...".to_vec()), "wrong_kind: Other");
    assert_eq!(code(data("kinds/locked.xlsx")), "wrong_kind: Locked");
    for bad in [
        "<row><c t=\"s\"><v>7</v></c></row>",
        "<row><c><v>abc</v></c></row>",
        "<row><c t=\"str\"><v>&nbsp;</v></c></row>",
        "<row><c><v>1</v>",
        "<row><c r=\"A1",
        "<!DOCTYPE a><row/>",
        "<row><c t=\"str\"><v>\u{1}<!</v></c></row>",
    ] {
        let sheet = book(bad, "");
        assert_eq!(code(sheet), "damaged: xl/s.xml", "{bad}");
    }
    for name in ["1", "XFE1", "A0", "a1b"] {
        let sheet = book(&format!("<row><c r=\"{name}\"><v>1</v></c></row>"), "");
        assert_eq!(code(sheet), format!("damaged: xl/s.xml: cell {name}"));
    }
    // One bit of a cell changed.
    let mut changed = book("<row><c><v>1234</v></c></row>", "");
    let at = changed.windows(4).position(|w| w == b"1234").unwrap();
    changed[at] = b'9';
    assert_eq!(code(changed), "damaged: xl/s.xml");
    let missing = zip(&[
        ("[Content_Types].xml", TYPES.as_bytes()),
        ("_rels/.rels", ROOT.as_bytes()),
    ]);
    assert_eq!(code(missing), "damaged: xl/workbook.xml");
}

#[test]
fn a_workbook_has_limits() {
    let most = Limits::default();
    let limits = |limits| ReadOptions { limits, ..bare() };
    let row = |n: usize| format!("<row r=\"{n}\"><c r=\"C{n}\"><v>1</v></c></row>");
    let two = book(&(row(1) + &row(2)), "<si><t>text</t></si>");
    let is = |l: Limits| read(two.clone(), &limits(l)).map(|r| r.len());
    assert_eq!(
        is(Limits {
            rows: 2,
            columns: 3,
            ..most
        }),
        Ok(2)
    );
    assert_eq!(
        is(Limits { rows: 1, ..most }).unwrap_err(),
        "too_large: rows"
    );
    assert_eq!(
        is(Limits { columns: 2, ..most }).unwrap_err(),
        "too_large: columns"
    );
    assert_eq!(
        is(Limits { texts: 4, ..most }).unwrap_err(),
        "too_large: texts"
    );
    assert_eq!(
        is(Limits {
            unpacked: 1000,
            ..most
        })
        .unwrap_err(),
        "too_large: unpacked"
    );
    let long = book(
        &format!("<row><c t=\"str\"><v>{}</v></c></row>", "x".repeat(200_000)),
        "",
    );
    assert_eq!(
        read(
            long.clone(),
            &limits(Limits {
                cell: 1 << 16,
                ..most
            })
        )
        .unwrap_err(),
        "too_large: cell"
    );
    assert_eq!(read(long, &bare()).unwrap()[0].len(), 200_004);
    // Cells that are only coloured are none.
    let coloured = "<row r=\"1\"><c r=\"A1\"><v>1</v></c><c r=\"XFD1\" s=\"0\"/></row>";
    assert_eq!(read(book(coloured, ""), &bare()).unwrap(), ["1: 1"]);
}

#[test]
fn a_header_is_found_by_its_names() {
    let text = |t: &str| format!("<c t=\"str\"><v>{t}</v></c>");
    let row = |cells: &[&str]| {
        let cells: String = cells.iter().map(|c| text(c)).collect();
        format!("<row>{cells}</row>")
    };
    let table = [
        row(&["Price list", "unit"]),
        row(&["Example Ltd"]),
        row(&["No.", " Unit\nPrice ", "ITEM"]),
        row(&["1", "2", "3"]),
    ]
    .concat();
    let with = |names: &[&str]| ReadOptions {
        header: Header::Names(names.iter().map(|n| (*n).to_owned()).collect()),
        ..ReadOptions::default()
    };
    let reader = open(book(&table, ""), &with(&["item", "unit price"])).unwrap();
    assert_eq!(reader.header(), ["No.", "Unit\nPrice", "ITEM"]);
    assert_eq!(reader.column("UNIT  price"), Some(1));
    assert_eq!(reader.column("unit"), None);
    let none = open(book(&table, ""), &with(&["item", "weight"]));
    assert_eq!(none.unwrap_err().code(), "no_header");
    let csv = b"Report;\nNo;Item;Unit price\n1;2;3\n".to_vec();
    let mut reader = open(csv, &with(&["unit PRICE"])).unwrap();
    assert_eq!(rows(&mut reader).unwrap(), ["3: '1 | '2 | '3"]);
}

/// A workbook of one sheet with something before and behind its rows.
fn around(before: &str, rows: &str, behind: &str) -> Vec<u8> {
    book(
        &format!("</sheetData>{before}<sheetData>{rows}</sheetData>{behind}<sheetData>"),
        "",
    )
}

#[test]
fn merged_cells_can_all_have_the_value() {
    let table = r#"<row r="1"><c r="A1" t="str"><v>mergeCells</v></c></row><row r="2"><c r="A2" t="str"><v>Ann</v></c><c r="B2"><v>1</v></c></row><row r="3"><c r="B3"><v>2</v></c></row><row r="5"><c r="B5"><v>3</v></c><c r="C5" t="b"><v>1</v></c></row><row r="6"><c r="B6"><v>4</v></c></row>"#;
    let merged = r#"<mergeCells><mergeCell ref="C5:E5"/><mergeCell ref="A2:A5"/><mergeCell ref="A6:A9"/></mergeCells>"#;
    let file = around("", table, merged);
    let options = ReadOptions {
        repeat_merged: true,
        ..bare()
    };
    let mut reader = open(file.clone(), &options).unwrap();
    assert_eq!(reader.merged().len(), 3);
    assert_eq!(
        rows(&mut reader).unwrap(),
        [
            "1: 'mergeCells",
            "2: 'Ann | 1",
            "3: 'Ann | 2",
            "5: 'Ann | 3 | true | true | true",
            "6: - | 4"
        ]
    );
    assert_eq!(read(file, &bare()).unwrap()[2], "3: - | 2");
    // One cell of a small file may not stand for millions.
    let rows = "<row><c><v>1</v></c></row>".repeat(2000);
    let wide = around(
        "",
        &rows,
        "<mergeCells><mergeCell ref=\"A1:XFD2000\"/></mergeCells>",
    );
    let options = ReadOptions {
        limits: Limits {
            rows: 2000,
            ..Limits::default()
        },
        ..options
    };
    assert_eq!(read(wide, &options).unwrap_err(), "too_large: repeats");
}

#[test]
fn formulas_are_given_beside_their_values() {
    let table = r#"<row r="1"><c r="A1"><f>B1*$C$1&amp;""</f><v>6</v></c><c r="B1"><f>1+1</f></c><c r="C1"><v>3</v></c></row>
        <row r="2"><c r="A2"><f t="shared" ref="A2:B4" si="0">B1+SUM($B$1:B2)+Other!A1</f><v>1</v></c><c r="B2"><f t="shared" si="0"/><v>2</v></c></row>
        <row r="4"><c r="A4" t="str"><f t="shared" si="0"/><v>x</v></c><c r="B4"><f t="shared" si="9"/><v>7</v></c></row><row r="5"><c r="D5"><f>NOW()</f></c></row>"#;
    let options = ReadOptions {
        formulas: true,
        ..bare()
    };
    let mut reader = open(book(table, ""), &options).unwrap();
    let mut all = Vec::new();
    while let Some(row) = reader.next().unwrap() {
        for column in 0..4 {
            if let Some(formula) = row.formula(column) {
                let value = row.get(column).text().into_owned();
                all.push(format!("{}.{column} {formula} = {value}", row.number()));
            }
        }
    }
    assert_eq!(
        all,
        [
            "1.0 B1*$C$1&\"\" = 6",
            "1.1 1+1 = ",
            "2.0 B1+SUM($B$1:B2)+Other!A1 = 1",
            "2.1 C1+SUM($B$1:C2)+Other!B1 = 2",
            "4.0 B3+SUM($B$1:B4)+Other!A3 = x",
            "5.3 NOW() = ",
        ]
    );
    let mut reader = open(book(table, ""), &bare()).unwrap();
    assert_eq!(reader.next().unwrap().unwrap().formula(0), None);
}

#[test]
fn hidden_columns_are_told() {
    let columns = r#"<cols><col min="1" max="1" width="9"/><col min="2" max="3" hidden="1"/><col min="5" max="16384" width="0"/></cols>"#;
    let file = around(columns, "<row><c><v>1</v></c></row>", "");
    let mut reader = open(file, &bare()).unwrap();
    reader.next().unwrap();
    let hidden: Vec<bool> = (0..6).map(|c| reader.is_column_hidden(c)).collect();
    assert_eq!(hidden, [false, true, true, false, true, true]);
}

#[test]
fn pictures_are_given_with_their_cells() {
    // Written by XlsxWriter: two that lie on the sheet, two put into cells as Excel does.
    let mut reader = open(data("xlsx/pictures.xlsx"), &ReadOptions::default()).unwrap();
    let all = reader.pictures().unwrap();
    let said: Vec<_> = all
        .iter()
        .map(|p| (p.row, p.column, p.name.as_str(), p.extension.as_str()))
        .collect();
    assert_eq!(
        said,
        [
            (2, 1, "a red bolt", "png"),
            (2, 2, "", "png"),
            (3, 1, "red.png", "png"),
            (3, 2, "", "png"),
        ]
    );
    assert_eq!(all[0].bytes, all[3].bytes);
    assert_ne!(all[0].bytes, all[1].bytes);
    assert!(reader.is_column_hidden(4) && !reader.is_column_hidden(2));
    // The rows begin again behind it.
    assert_eq!(reader.next().unwrap().unwrap().get(0).text(), "Bolt");
    reader.sheet(&Pick::At(1), Header::None).unwrap();
    assert!(reader.pictures().unwrap().is_empty());
    let options = ReadOptions {
        limits: Limits {
            pictures: 100,
            ..Limits::default()
        },
        ..ReadOptions::default()
    };
    let mut reader = open(data("xlsx/pictures.xlsx"), &options).unwrap();
    assert_eq!(
        reader.pictures().unwrap_err().to_string(),
        "too_large: pictures"
    );
}

/// WPS Office keeps the pictures of cells in a part of its own, and names them in a formula.
#[test]
fn pictures_of_wps_office_are_found() {
    let sheet = r#"<worksheet><sheetData><row r="2"><c r="B2" t="str"><f>_xlfn.DISPIMG(&quot;ID_7&quot;,1)</f><v>=DISPIMG("ID_7",1)</v></c></row></sheetData></worksheet>"#;
    let images = r#"<etc:cellImages xmlns:etc="http://www.wps.cn/officeDocument/2017/etCustomData" xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><etc:cellImage><xdr:pic><xdr:nvPicPr><xdr:cNvPr id="2" name="ID_7" descr="nut"/></xdr:nvPicPr><xdr:blipFill><a:blip r:embed="rId1"/></xdr:blipFill></xdr:pic></etc:cellImage></etc:cellImages>"#;
    let related = r#"<Relationships><Relationship Id="rId1" Type="http://x/image" Target="media/image1.png"/></Relationships>"#;
    let book = r#"<workbook><sheets><sheet name="S" sheetId="1" r:id="a"/></sheets></workbook>"#;
    let sheets = r#"<Relationships><Relationship Id="a" Type="http://x/worksheet" Target="s.xml"/></Relationships>"#;
    let picture = crate::looks::png(2, 2, [1, 2, 3]);
    let file = zip(&[
        ("[Content_Types].xml", TYPES.as_bytes()),
        ("_rels/.rels", ROOT.as_bytes()),
        ("xl/workbook.xml", book.as_bytes()),
        ("xl/_rels/workbook.xml.rels", sheets.as_bytes()),
        ("xl/s.xml", sheet.as_bytes()),
        ("xl/cellimages.xml", images.as_bytes()),
        ("xl/_rels/cellimages.xml.rels", related.as_bytes()),
        ("xl/media/image1.png", &picture),
    ]);
    let all = open(file, &bare()).unwrap().pictures().unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(
        (all[0].row, all[0].column, all[0].name.as_str()),
        (2, 1, "nut")
    );
    assert_eq!(*all[0].bytes, picture);
}

#[test]
fn a_text_of_its_own_counts_before_the_value_beside_it() {
    let row = r#"<row><c t="inlineStr"><v>1.0</v><is><r><t>1.</t></r><r><t>01</t></r></is></c><c t="inlineStr"><is><t>a</t></is><v>b</v></c></row>"#;
    assert_eq!(read(book(row, ""), &bare()).unwrap(), ["1: '1.01 | 'a"]);
}
