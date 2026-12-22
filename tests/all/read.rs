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
    let rows = r#"<!-- a > b --><x:row r="3" xmlns:x="m"><x:c r='B3' t="inlineStr"><x:is><x:t>a<![CDATA[<b>&]]>c</x:t><x:rPh><x:t>no</x:t></x:rPh></x:is></x:c><x:c t="s"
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
    assert_eq!(code(data("kinds/a.xls")), "wrong_kind: Xls");
    assert_eq!(code(data("kinds/locked.xlsx")), "wrong_kind: Locked");
    for bad in [
        "<row><c t=\"s\"><v>7</v></c></row>",
        "<row><c><v>abc</v></c></row>",
        "<row><c r=\"1\"><v>1</v></c></row>",
        "<row><c r=\"XFE1\"><v>1</v></c></row>",
        "<row><c t=\"str\"><v>&nbsp;</v></c></row>",
        "<row><c><v>1</v>",
        "<row><c r=\"A1",
        "<!DOCTYPE a><row/>",
        "<row><c t=\"str\"><v>\u{1}<!</v></c></row>",
    ] {
        let sheet = book(bad, "");
        assert_eq!(code(sheet), "damaged: xl/s.xml", "{bad}");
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
