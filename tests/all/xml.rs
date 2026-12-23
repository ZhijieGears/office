//! XML as programs other than Excel write it: every element is read by its own language, and one way of several.

use crate::common::{bare, parts, read};

const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const WAYS: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";
const X14: &str = "http://schemas.microsoft.com/office/spreadsheetml/2009/9/main";

fn sheet(rows: &str) -> Vec<u8> {
    let sheet = format!(
        "<worksheet xmlns=\"{MAIN}\" xmlns:mc=\"{WAYS}\" xmlns:f=\"urn:x\" xmlns:x14=\"{X14}\"><sheetData>{rows}</sheetData></worksheet>"
    );
    parts(sheet.as_bytes(), b"<sst/>")
}

fn utf16(text: &str, mark: bool, big: bool) -> Vec<u8> {
    let mark = mark.then_some(0xFEFF);
    let units = mark.into_iter().chain(text.encode_utf16());
    units
        .flat_map(|u| {
            if big {
                u.to_be_bytes()
            } else {
                u.to_le_bytes()
            }
        })
        .collect()
}

#[test]
fn a_part_is_read_in_the_encoding_it_is_in() {
    let rows = "<sheetData><row r=\"1\"><c r=\"A1\" t=\"inlineStr\"><is><t>é北😀</t></is></c><c r=\"B1\" t=\"s\"><v>0</v></c></row></sheetData>";
    // Longer than any piece that is read at once.
    let long = "<!-- filled up -->".repeat(60_000);
    let sheet = format!("<worksheet xmlns=\"{MAIN}\">{long}{rows}{long}</worksheet>");
    let texts = format!("<sst xmlns=\"{MAIN}\"><si><t>ü</t></si></sst>");
    for (mark, big) in [(true, false), (true, true), (false, false), (false, true)] {
        let file = parts(&utf16(&sheet, mark, big), &utf16(&texts, mark, big));
        assert_eq!(
            read(file, &bare()).unwrap(),
            ["1: 'é北😀 | 'ü"],
            "{mark} {big}"
        );
    }
    let sheet = b"<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?><worksheet><sheetData><row><c t=\"inlineStr\"><is><t>\xE9</t></is></c></row></sheetData></worksheet>";
    assert_eq!(read(parts(sheet, b"<sst/>"), &bare()).unwrap(), ["1: 'é"]);
}

#[test]
fn only_what_is_a_cells_own_counts() {
    let row = |cell: &str| format!("<row r=\"1\">{cell}</row>");
    for (what, rows, is) in [
        ("two values", row("<c r=\"A1\"><v>1</v><v>2</v></c>"), "2"),
        (
            "its type says which",
            row("<c r=\"A1\" t=\"str\"><v>v</v><is><t>is</t></is></c>"),
            "'v",
        ),
        (
            "or the other",
            row("<c r=\"A1\" t=\"inlineStr\"><v>1</v><is><t>is</t></is></c>"),
            "'is",
        ),
        (
            "what is put in for later",
            row(
                "<c r=\"A1\"><v>1</v><extLst><ext><v>6</v><row r=\"9\"><c><v>9</v></c></row></ext></extLst></c>",
            ),
            "1",
        ),
        (
            "somebody else's",
            row("<c r=\"A1\"><f:v>6</f:v><v>2</v><f:x><v>6</v><row r=\"9\"/></f:x></c>"),
            "2",
        ),
        (
            "of another name for the same",
            format!("<p:row xmlns:p=\"{MAIN}\" r=\"1\"><p:c r=\"A1\"><p:v>3</p:v></p:c></p:row>"),
            "3",
        ),
        (
            "of the same name for another",
            row("<c r=\"A1\"><v>4</v><v xmlns=\"urn:x\">6</v></c>"),
            "4",
        ),
    ] {
        assert_eq!(
            read(sheet(&rows), &bare()).unwrap(),
            [format!("1: {is}")],
            "{what}"
        );
    }
}

#[test]
fn one_way_of_several_is_read() {
    let way = |name: &str, asks: &str, n: u32| {
        format!("<mc:{name}{asks}><row r=\"1\"><c r=\"A1\"><v>{n}</v></c></row></mc:{name}>")
    };
    let known = format!(" Requires=\"m\" xmlns:m=\"{MAIN}\"");
    for (ways, is) in [
        (
            vec![("Choice", " Requires=\"x14\"", 1), ("Fallback", "", 2)],
            "1: 2",
        ),
        (
            vec![
                ("Choice", " Requires=\"f\"", 1),
                ("Choice", known.as_str(), 2),
                ("Fallback", "", 3),
            ],
            "1: 2",
        ),
        (
            vec![("Choice", known.as_str(), 1), ("Choice", known.as_str(), 2)],
            "1: 1",
        ),
        (vec![("Choice", "", 1), ("Fallback", "", 2)], "1: 2"),
    ] {
        let ways: String = ways
            .iter()
            .map(|(name, asks, n)| way(name, asks, *n))
            .collect();
        let rows = format!("<mc:AlternateContent>{ways}</mc:AlternateContent>");
        assert_eq!(read(sheet(&rows), &bare()).unwrap(), [is], "{ways}");
    }
}

/// The same holds for what the texts of all sheets are kept in.
#[test]
fn shared_texts_are_read_the_same_way() {
    let texts = format!(
        "<sst xmlns=\"{MAIN}\" xmlns:f=\"urn:x\"><f:si><t>no</t></f:si><si><t>a</t><f:t>no</f:t><rPh sb=\"0\" eb=\"1\"><t>no</t></rPh><extLst><t>no</t></extLst></si><si><r><t>b</t></r></si></sst>"
    );
    let rows = "<row r=\"1\"><c t=\"s\"><v>0</v></c><c t=\"s\"><v>1</v></c></row>";
    assert_eq!(
        read(
            parts(
                format!("<worksheet><sheetData>{rows}</sheetData></worksheet>").as_bytes(),
                texts.as_bytes()
            ),
            &bare()
        )
        .unwrap(),
        ["1: 'a | 'b"]
    );
}

/// A cell named otherwise than Excel does is where its name says; where it says nothing, nobody guesses.
#[test]
fn a_cell_is_where_its_name_says() {
    let rows = |cells: &str| sheet(&format!("<row r=\"3\">{cells}</row>"));
    let is = |name: &str| {
        read(
            rows(&format!("<c><v>1</v></c><c r=\"{name}\"><v>2</v></c>")),
            &bare(),
        )
    };
    assert_eq!(is("2_3").unwrap(), ["3: 1 | 2"]);
    assert_eq!(is("4_3").unwrap(), ["3: 1 | - | - | 2"]);
    assert_eq!(is("c3").unwrap(), ["3: 1 | - | 2"]);
    for name in ["2_4", "B4", "B", "3", "", "2", "0_3", "?"] {
        assert_eq!(
            is(name).unwrap_err(),
            format!("damaged: xl/s.xml: cell {name}")
        );
    }
    let row = sheet("<row r=\"x\"><c><v>1</v></c></row>");
    assert_eq!(read(row, &bare()).unwrap_err(), "damaged: xl/s.xml: row x");
}

/// A sheet that is not said to be hidden is shown, whatever else is said of it; names may be written as Windows writes paths.
#[test]
fn what_others_write_is_read() {
    let types = crate::common::TYPES;
    let book = "<workbook><sheets><sheet name=\"S\" state=\"show\" r:id=\"a\"/><sheet name=\"T\" state=\"hidden\" r:id=\"a\"/></sheets></workbook>";
    let lines = "<Relationships><Relationship Id=\"a\" Type=\"http://x/worksheet\" Target=\"/xl/s.xml\"/></Relationships>";
    let file = crate::common::zip(&[
        ("[Content_Types].xml", types.as_bytes()),
        ("_rels\\.rels", crate::common::ROOT.as_bytes()),
        ("xl\\workbook.xml", book.as_bytes()),
        ("xl\\_rels\\workbook.xml.rels", lines.as_bytes()),
        (
            "xl\\s.xml",
            b"<worksheet><sheetData><row><c><v>1</v></c></row></sheetData></worksheet>",
        ),
    ]);
    assert_eq!(read(file.clone(), &bare()).unwrap(), ["1: 1"]);
    let reader = crate::common::open(file, &bare()).unwrap();
    let hidden: Vec<bool> = reader.sheets().iter().map(|s| s.hidden).collect();
    assert_eq!(hidden, [false, true]);
}
