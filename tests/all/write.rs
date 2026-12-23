use std::io::Cursor;

use jiff::SignedDuration;
use jiff::civil::{date, datetime, time};
use office::{Column, Header, Kind, Pick, ReadOptions, Value, WorkbookOptions, Writer};

use crate::common::{open, part, rows};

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

fn one(columns: Vec<Column>, rows: &[&[Value<'_>]]) -> Result<Vec<u8>, String> {
    let mut w = Writer::workbook(Vec::new(), &WorkbookOptions::default()).unwrap();
    w.sheet("S", columns).map_err(|e| e.to_string())?;
    for row in rows {
        w.row(row.iter().copied()).map_err(|e| e.to_string())?;
    }
    w.finish().map_err(|e| e.to_string())
}

fn sheet_of(file: &[u8]) -> String {
    part(file, "xl/worksheets/sheet1.xml")
}

/// A number of which a workbook keeps all is one, however long it is written; what it cannot keep is a text, and never left out of a total.
#[test]
fn large_amounts_count() {
    let whole = [
        Value::Money(1_000_000_000_000_000, "IDR"),
        Value::Int(1_000_000_000_000_000),
        Value::Int(-9_000_000_000_000_000_000),
        Value::Number("1000000000000000.00"),
        Value::Number("0.00000000000000000012500"),
        Value::Money(123_456_789_012_345_000, "KWD"),
    ];
    let sum = || Column::new("a").total(office::Total::Sum);
    for value in whole {
        let sheet = sheet_of(&one(vec![sum()], &[&[value]]).unwrap());
        assert!(
            sheet.contains("<c r=\"A2\"") && sheet.matches("inlineStr").count() == 1,
            "{value:?} {sheet}"
        );
    }
    let sheet = sheet_of(&one(vec![sum()], &[&[whole[0]], &[Value::Number("1.5")]]).unwrap());
    assert!(
        sheet.contains("<f>SUBTOTAL(9,A2:A3)</f><v>10000000000001.5</v>"),
        "{sheet}"
    );
    for value in [
        Value::Int(1_234_567_890_123_456),
        Value::Number("0.1234567890123456"),
        Value::Money(i64::MIN, "EUR"),
        Value::Date(date(1899, 1, 1)),
    ] {
        assert_eq!(
            one(vec![sum()], &[&[value]]).unwrap_err(),
            "bad_value: total in row 2, column 0"
        );
        one(
            vec![Column::new("a").total(office::Total::Count)],
            &[&[value]],
        )
        .unwrap();
        one(vec![Column::new("a")], &[&[value]]).unwrap();
    }
    one(vec![sum()], &[&[Value::Text("n/a")], &[Value::Empty]]).unwrap();
}

/// Folding a group away is no filter: the total stays what it is.
#[test]
fn totals_count_rows_that_are_hidden_by_hand() {
    for table in [false, true] {
        let mut w = Writer::workbook(Vec::new(), &WorkbookOptions::default()).unwrap();
        let options = office::SheetOptions {
            table,
            ..office::SheetOptions::from("S")
        };
        use office::Total::{Average, Count, Least, Most, Sum};
        let columns = [Sum, Average, Count, Least, Most].map(|t| Column::new(t_name(t)).total(t));
        w.sheet(options, columns.into()).unwrap();
        let hidden = office::RowOptions {
            hidden: true,
            ..office::RowOptions::default()
        };
        w.row_with(&hidden, [Value::Int(3); 5]).unwrap();
        w.row([Value::Int(4); 5]).unwrap();
        let file = w.finish().unwrap();
        let sheet = sheet_of(&file);
        for (n, value) in [(9, "7"), (1, "3.5"), (3, "2"), (5, "3"), (4, "4")] {
            let (_, rest) = sheet
                .split_once(&format!("<f>SUBTOTAL({n},"))
                .unwrap_or_else(|| panic!("{sheet}"));
            assert!(
                rest.split_once("</f>")
                    .unwrap()
                    .1
                    .starts_with(&format!("<v>{value}</v>")),
                "{n} {rest}"
            );
        }
        if table {
            let table = part(&file, "xl/tables/table1.xml");
            assert!(
                table.contains("totalsRowFunction=\"custom\"")
                    && table
                        .contains("<totalsRowFormula>SUBTOTAL(9,Table1[Sum])</totalsRowFormula>"),
                "{table}"
            );
        }
    }
}

fn t_name(total: office::Total) -> &'static str {
    match total {
        office::Total::Sum => "Sum",
        office::Total::Average => "Average",
        office::Total::Count => "Count",
        office::Total::Least => "Least",
        office::Total::Most => "Most",
    }
}

/// The last row is a total where one is asked for, and there is no row behind the last.
#[test]
fn a_sheet_that_is_full_says_so() {
    let options = WorkbookOptions {
        level: 1,
        ..WorkbookOptions::default()
    };
    for (column, fit) in [
        (Column::new("a"), 1_048_575),
        (Column::new("a").total(office::Total::Sum), 1_048_574),
    ] {
        let mut w = Writer::workbook(Vec::new(), &options).unwrap();
        w.sheet("S", vec![column]).unwrap();
        for _ in 0..fit {
            w.row([Value::Int(1)]).unwrap();
        }
        assert_eq!(
            w.row([Value::Int(1)]).unwrap_err().to_string(),
            "too_large: rows"
        );
        w.finish().unwrap();
    }
}

#[test]
fn newer_functions_are_written_as_excel_keeps_them() {
    let column = Column::new("a").check(office::Check::Formula("IFS(A{row}>1,TRUE)".into()));
    let formula = Value::Formula("=XLOOKUP(1,B:B,C:C)&\"IFS(\"", &Value::Empty);
    let sheet = sheet_of(&one(vec![column], &[&[formula]]).unwrap());
    assert!(
        sheet.contains("<f>_xlfn.XLOOKUP(1,B:B,C:C)&amp;\"IFS(\"</f>"),
        "{sheet}"
    );
    assert!(
        sheet.contains("<formula1>_xlfn.IFS(A2&gt;1,TRUE)</formula1>"),
        "{sheet}"
    );
}

/// What Excel would call a broken file is told when it is given.
#[test]
fn what_makes_a_file_broken_is_refused() {
    for format in [
        "0.0.0[",
        "\"x",
        "0;0;0;0;0",
        "0\\",
        "\u{1}0",
        &"0".repeat(256),
    ] {
        assert_eq!(
            one(vec![Column::new("a").format(format)], &[]).unwrap_err(),
            "bad_value: format in row 0, column 0"
        );
        let style = office::Style {
            format: Some(format.into()),
            ..office::Style::default()
        };
        let styled = Value::Styled(&Value::Int(1), &style);
        assert_eq!(
            one(vec![Column::new("a")], &[&[styled]]).unwrap_err(),
            "bad_value: format in row 2, column 0"
        );
    }
    for format in [
        "#,##0.00 \"€\";[Red]-#,##0.00 \\€",
        "_-* #,##0_-;0;\"-\";@",
        "[h]:mm",
        "yyyy\"年\"m\"月\"",
    ] {
        one(vec![Column::new("a").format(format)], &[]).unwrap();
    }
    for width in [f64::NAN, f64::INFINITY, -1.0, 256.0] {
        assert_eq!(
            one(vec![Column::new("a").width(width)], &[]).unwrap_err(),
            "bad_value: size in row 0, column 0"
        );
    }
    for height in [f64::NAN, f64::INFINITY, -1.0] {
        let mut w = Writer::workbook(Vec::new(), &WorkbookOptions::default()).unwrap();
        w.sheet("S", vec![Column::new("a")]).unwrap();
        let row = office::RowOptions {
            height: Some(height),
            ..office::RowOptions::default()
        };
        assert_eq!(
            w.row_with(&row, [Value::Int(1)]).unwrap_err().to_string(),
            "bad_value: size in row 2, column 0"
        );
        w.row(["x"]).unwrap();
        w.finish().unwrap();
    }
    let table = office::SheetOptions {
        table: true,
        ..office::SheetOptions::from("S")
    };
    let mut w = Writer::workbook(Vec::new(), &WorkbookOptions::default()).unwrap();
    assert_eq!(
        w.sheet(table.clone(), vec![Column::new("x".repeat(300))])
            .unwrap_err()
            .code(),
        "bad_name"
    );
    // Characters that mean something in a reference are told apart by a sign before them.
    w.sheet(
        table,
        vec![Column::new("a@b#[c]'d").total(office::Total::Sum)],
    )
    .unwrap();
    w.row([Value::Int(1)]).unwrap();
    let sheet = sheet_of(&w.finish().unwrap());
    assert!(sheet.contains("Table1[a'@b'#'[c']''d]"), "{sheet}");
}
