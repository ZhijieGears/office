use std::io::Cursor;

use office::{Kind, kind, lock, unlock};

use crate::common::{bare, data, read};

/// Bytes that only look like chance.
fn random() -> [u8; 144] {
    let mut n = 7_u8;
    std::array::from_fn(|_| {
        n = n.wrapping_mul(29).wrapping_add(91);
        n
    })
}

#[test]
fn a_file_is_locked_and_opened_again() {
    for name in ["xlsx/openpyxl.xlsx", "kinds/a.docx", "kinds/a.pptx"] {
        let file = data(name);
        let locked = lock(&file, "Pässwort 1", &random()).unwrap();
        assert_eq!(kind(Cursor::new(&locked)).unwrap(), Kind::Locked, "{name}");
        assert_eq!(unlock(&locked, "Pässwort 1").unwrap(), file, "{name}");
        assert_eq!(
            unlock(&locked, "Passwort 1").unwrap_err().code(),
            "password"
        );
        if let Ok(folder) = std::env::var("OFFICE_SAMPLES") {
            let name = name.replace('/', "-");
            std::fs::write(format!("{folder}/locked-{name}"), &locked).unwrap();
        }
    }
}

/// Larger than the small streams of a compound file, and than the first table of its sectors.
#[test]
fn files_of_every_size_are_locked() {
    use office::{Column, Value, WorkbookOptions, Writer};
    let options = WorkbookOptions {
        level: 1,
        ..WorkbookOptions::default()
    };
    let mut w = Writer::workbook(Vec::new(), &options).unwrap();
    w.sheet("S", vec![Column::new("a")]).unwrap();
    let mut n = 1_u64;
    for _ in 0..400_000 {
        n = n.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        w.row([Value::Text(&format!("{n:x}"))]).unwrap();
    }
    let file = w.finish().unwrap();
    assert!(file.len() > 7 << 20, "{}", file.len());
    let locked = lock(&file, "x", &random()).unwrap();
    assert!(unlock(&locked, "x").unwrap() == file);
}

#[test]
fn what_other_programs_locked_is_opened() {
    // Not locked by this crate.
    let file = unlock(&data("kinds/locked.xlsx"), "secret").unwrap();
    assert_eq!(kind(Cursor::new(&file)).unwrap(), Kind::Xlsx);
    assert!(read(file, &bare()).is_ok());
}

#[test]
fn a_file_without_a_lock_is_none() {
    assert_eq!(
        unlock(&data("kinds/a.docx"), "x").unwrap_err().to_string(),
        "wrong_kind: Docx"
    );
    assert_eq!(
        unlock(b"%PDF", "x").unwrap_err().to_string(),
        "wrong_kind: Other"
    );
    assert_eq!(
        lock(&data("kinds/a.xls"), "x", &random())
            .unwrap_err()
            .to_string(),
        "wrong_kind: Xls"
    );
    let locked = data("kinds/locked.xlsx");
    assert_eq!(
        lock(&locked, "x", &random()).unwrap_err().to_string(),
        "wrong_kind: Locked"
    );
}

/// Whoever changes a byte without the password is found out, wherever it is.
#[test]
fn a_file_that_was_changed_is_not_opened() {
    let file = data("xlsx/openpyxl.xlsx");
    let locked = lock(&file, "x", &random()).unwrap();
    let mut found = 0;
    for part in 1..8 {
        let mut changed = locked.clone();
        changed[locked.len() * part / 8] ^= 1;
        // What lies between the parts may change: nothing of the file stands there.
        match unlock(&changed, "x") {
            Ok(back) => assert_eq!(back, file),
            Err(e) => found += usize::from(e.to_string() == "damaged: EncryptedPackage"),
        }
    }
    assert!(found > 1, "{found}");
}
