use std::io::Cursor;

use office::{Kind, kind};

use crate::common::{ROOT, TYPES, data, zip};

fn of(file: Vec<u8>) -> Result<Kind, String> {
    kind(Cursor::new(file)).map_err(|e| e.to_string())
}

/// Files real programs made: python-docx, python-pptx, openpyxl, LibreOffice, msoffcrypto.
#[test]
fn a_file_is_what_is_in_it() {
    for (file, is) in [
        ("kinds/a.docx", Kind::Docx),
        ("kinds/a.dotx", Kind::Dotx),
        ("kinds/a.pptx", Kind::Pptx),
        ("xlsx/openpyxl.xlsx", Kind::Xlsx),
        ("xlsx/libreoffice.xlsx", Kind::Xlsx),
        ("kinds/a.doc", Kind::Doc),
        ("kinds/a.xls", Kind::Xls),
        ("kinds/a.ppt", Kind::Ppt),
        ("kinds/a.odt", Kind::Odt),
        ("kinds/a.ods", Kind::Ods),
        ("kinds/a.odp", Kind::Odp),
        ("kinds/locked.xlsx", Kind::Locked),
        ("csv/detect-00.csv", Kind::Other),
    ] {
        assert_eq!(of(data(file)), Ok(is), "{file}");
    }
    assert_eq!(of(Vec::new()), Ok(Kind::Other));
    assert_eq!(of(zip(&[("a.txt", b"hello")])), Ok(Kind::Zip));
    assert_eq!(of(zip(&[])), Ok(Kind::Zip));
}

#[test]
fn macros_are_found_whatever_a_file_calls_itself() {
    let parts = |types: &str, more: &str| {
        zip(&[
            ("[Content_Types].xml", types.as_bytes()),
            ("_rels/.rels", ROOT.as_bytes()),
            ("xl/workbook.xml", b"<workbook/>"),
            (more, b"x"),
        ])
    };
    assert_eq!(of(parts(TYPES, "xl/other.bin")), Ok(Kind::Xlsx));
    assert_eq!(of(parts(TYPES, "XL/vbaProject.bin")), Ok(Kind::Xlsm));
    let main = "vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml";
    let armed = TYPES.replace(main, "vnd.ms-excel.sheet.macroEnabled.main+xml");
    assert_eq!(of(parts(&armed, "x")), Ok(Kind::Xlsm));
    let binary = TYPES.replace(main, "vnd.ms-excel.sheet.binary.macroEnabled.main");
    assert_eq!(of(parts(&binary, "x")), Ok(Kind::Xlsb));
    let template = TYPES.replace("sheet.main", "template.main");
    assert_eq!(of(parts(&template, "x")), Ok(Kind::Xltx));
}

#[test]
fn an_archive_that_is_not_right_is_refused() {
    let good = data("xlsx/openpyxl.xlsx");
    for cut in [30, 600, good.len() / 2, good.len() - 10] {
        assert!(
            of(good[..cut].to_vec()).unwrap_err().starts_with("damaged"),
            "{cut}"
        );
    }
    let doc = data("kinds/a.doc");
    assert!(of(doc[..600].to_vec()).unwrap_err().starts_with("damaged"));
    let twice = zip(&[("a.xml", b"1"), ("A.xml", b"2")]);
    assert_eq!(of(twice).unwrap_err(), "damaged");
    let names: Vec<String> = (0..10_001).map(|n| format!("{n}")).collect();
    let many: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), &b""[..])).collect();
    assert_eq!(of(zip(&many)).unwrap_err(), "too_large: parts");
    // Something in front of the archive, as in a program that unpacks itself.
    let mut hidden = b"PK\x03\x04 something else".to_vec();
    hidden.extend(&good);
    assert_eq!(of(hidden).unwrap_err(), "damaged");
    // A part that says it is large: the size stands 24 bytes into its line of the directory.
    let mut large = good.clone();
    let at = large.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
    large[at + 24..at + 28].copy_from_slice(&0x7FFF_FFFF_u32.to_le_bytes());
    assert_eq!(of(large).unwrap_err(), "too_large: unpacked");
    let declared = format!("<!DOCTYPE x [<!ENTITY a SYSTEM \"file:///etc/passwd\">]>{TYPES}");
    let declared = zip(&[("[Content_Types].xml", declared.as_bytes())]);
    assert_eq!(of(declared).unwrap_err(), "damaged: [Content_Types].xml");
}
