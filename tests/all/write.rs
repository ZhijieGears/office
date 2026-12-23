use std::io::Cursor;

use jiff::SignedDuration;
use jiff::civil::{date, datetime, time};
use office::{Column, Header, Kind, Pick, ReadOptions, Value, WorkbookOptions, Writer};

use crate::common::{open, rows};

fn sample() -> Vec<u8> {
    let options = WorkbookOptions {
        creator: Some("A & B".into()),
        created: Some(datetime(2026, 12, 22, 3, 0, 0, 0)),
        ..WorkbookOptions::default()
    };
    let mut w = Writer::workbook(Vec::new(), &options).unwrap();
    let columns = vec![
        Column::new("编号"),
        Column::new("Amount").currency(),
        Column::new("Day"),
        Column::new("Share").format("0.00%"),
        Column::new("Status").choices(["open", "closed, late"]),
        Column::new("Note").wrap().width(30.0),
        Column::new("Hours"),
        Column::new("Code").format("@"),
    ];
    w.sheet("Orders & more", columns).unwrap();
    let rows: [[Value; 8]; 4] = [
        [
            "00123".into(),
            Value::Money(123_450, "EUR"),
            Value::Date(date(2026, 3, 5)),
            Value::Number("0.125"),
            "open".into(),
            " =1+1\nsecond _x0041_ \u{1}".into(),
            Value::Duration(SignedDuration::from_mins(2170)),
            "7".into(),
        ],
        [
            Value::Link("order 7", "https://example.com/?a=1&b=2"),
            Value::Money(5, "JPY"),
            Value::DateTime(datetime(2026, 3, 5, 8, 30, 15, 250_000_000)),
            Value::Int(-3),
            Value::Bool(true),
            Value::Empty,
            Value::Time(time(23, 59, 59, 0)),
            Value::Int(5),
        ],
        [
            Value::Number("12345678901234567890"),
            Value::Money(-1, "KWD"),
            Value::Date(date(1899, 1, 1)),
            Value::Int(i64::MIN),
            Value::Link("no", "javascript:alert(1)"),
            Value::Empty,
            Value::Empty,
            Value::Empty,
        ],
        [Value::Empty; 8],
    ];
    for row in rows {
        w.row(row).unwrap();
    }
    let second = "Second".to_owned();
    w.sheet(&second, vec![Column::new("a")]).unwrap();
    assert_eq!(second.len(), 6);
    w.row([Some("x"), None]).unwrap_err();
    w.row(["x"]).unwrap();
    w.finish().unwrap()
}

#[test]
fn what_is_written_is_read_again() {
    let file = sample();
    assert_eq!(office::kind(Cursor::new(&file)).unwrap(), Kind::Xlsx);
    let mut reader = open(file.clone(), &ReadOptions::default()).unwrap();
    assert_eq!(reader.header()[..2], ["编号", "Amount"]);
    assert_eq!(
        rows(&mut reader).unwrap(),
        [
            "2: '00123 | 1234.5 | 2026-03-05 | 0.125 | 'open | ' =1+1\nsecond _x0041_ \u{1} | PT36H10M | '7",
            "3: 'order 7 | 5 | 2026-03-05T08:30:15.25 | -3 | true | - | 23:59:59 | 5",
            "4: '12345678901234567890 | -0.001 | '1899-01-01 | '-9223372036854775808 | 'no",
        ]
    );
    reader
        .sheet(&Pick::Name("Second".into()), Header::First)
        .unwrap();
    assert_eq!(rows(&mut reader).unwrap(), ["2: 'x"]);
    // The same again gives the same bytes.
    assert_eq!(file, sample());
    // What people may choose from is there, out of sight.
    assert!(reader.sheets()[2].hidden);
    reader.sheet(&Pick::At(2), Header::None).unwrap();
    assert_eq!(rows(&mut reader).unwrap(), ["1: 'open", "2: 'closed, late"]);
    if let Ok(folder) = std::env::var("OFFICE_SAMPLES") {
        std::fs::write(format!("{folder}/sample.xlsx"), &file).unwrap();
    }
}

#[test]
fn a_value_that_cannot_be_written_stops_only_its_row() {
    let mut w = Writer::workbook(Vec::new(), &WorkbookOptions::default()).unwrap();
    assert_eq!(w.row(["x"]).unwrap_err().code(), "no_sheet");
    w.sheet("S", vec![Column::new("a"), Column::new("b")])
        .unwrap();
    let mut wrong = |value: Value<'_>| {
        let e = w.row([Value::Link("x", "http://a"), value]).unwrap_err();
        e.to_string()
    };
    for bad in ["1,5", "", "1e5", ".5", "5.", "+1", "NaN", "--1"] {
        assert_eq!(
            wrong(Value::Number(bad)),
            "bad_value: number in row 2, column 1",
            "{bad}"
        );
    }
    assert_eq!(
        wrong(Value::Money(1, "eur")),
        "bad_value: currency in row 2, column 1"
    );
    assert_eq!(
        wrong(Value::Text(&"x".repeat(32_768))),
        "bad_value: long in row 2, column 1"
    );
    w.row(["中".repeat(32_767).as_str(), "b"]).unwrap();
    for name in [
        "",
        "s",
        "a/b",
        "'a",
        "a'",
        "a:b",
        "_choices",
        &"x".repeat(32),
    ] {
        assert_eq!(
            w.sheet(name, vec![]).unwrap_err().code(),
            "bad_name",
            "{name}"
        );
    }
    let file = w.finish().unwrap();
    let mut reader = open(file, &ReadOptions::default()).unwrap();
    assert_eq!(rows(&mut reader).unwrap().len(), 1);
    let empty = Writer::workbook(Vec::new(), &WorkbookOptions::default()).unwrap();
    assert_eq!(empty.finish().unwrap_err().code(), "no_sheet");
}

/// More rows than wait for the widths, more bytes than one buffer.
#[test]
fn many_rows_are_all_there() {
    let mut w = Writer::workbook(Vec::new(), &WorkbookOptions::default()).unwrap();
    w.sheet("S", vec![Column::new("n"), Column::new("text")])
        .unwrap();
    for n in 0..30_000 {
        let text = format!("第 {n} 行 {}", "x".repeat(n % 50));
        w.row([Value::Int(n as i64), Value::Text(&text)]).unwrap();
    }
    let mut reader = open(w.finish().unwrap(), &ReadOptions::default()).unwrap();
    let got = rows(&mut reader).unwrap();
    assert_eq!(got.len(), 30_000);
    for (n, row) in got.iter().enumerate() {
        assert_eq!(
            *row,
            format!("{}: {n} | '第 {n} 行 {}", n + 2, "x".repeat(n % 50))
        );
    }
}
