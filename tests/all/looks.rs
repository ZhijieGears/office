use jiff::civil::date;
use office::{
    Align, Border, Chart, ChartKind, Check, Column, Paper, Print, RowOptions, SheetOptions, Style,
    Total, Value, When, WorkbookOptions, Writer,
};

use crate::common::part;

/// A PNG of so many points, all of one colour.
pub fn png(width: u32, height: u32, rgb: [u8; 3]) -> Vec<u8> {
    let mut raw = Vec::new();
    for _ in 0..height {
        raw.push(0);
        raw.extend(rgb.repeat(width as usize));
    }
    let mut packed = Vec::with_capacity(raw.len() + 100);
    flate2::Compress::new(flate2::Compression::fast(), true)
        .compress_vec(&raw, &mut packed, flate2::FlushCompress::Finish)
        .unwrap();
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |name: &[u8], bytes: &[u8]| {
        out.extend((bytes.len() as u32).to_be_bytes());
        let all = [name, bytes].concat();
        out.extend(&all);
        out.extend(crc32fast::hash(&all).to_be_bytes());
    };
    let mut head = Vec::new();
    head.extend(width.to_be_bytes());
    head.extend(height.to_be_bytes());
    head.extend([8, 2, 0, 0, 0]);
    chunk(b"IHDR", &head);
    chunk(b"IDAT", &packed);
    chunk(b"IEND", b"");
    out
}

/// One of everything a workbook can have.
fn everything() -> Vec<u8> {
    let late = Style {
        color: Some(0xC0_0000),
        fill: Some(0xFF_E0E0),
        bold: true,
        ..Style::default()
    };
    let options = WorkbookOptions {
        title: Some("Orders <December>".into()),
        ..WorkbookOptions::default()
    };
    let mut w = Writer::workbook(Vec::new(), &options).unwrap();
    let orders = SheetOptions {
        titles: vec![
            "Orders of December".into(),
            "all branches, as of 2026-12-23".into(),
        ],
        header: Style {
            bold: true,
            color: Some(0xFF_FFFF),
            fill: Some(0x1F_4E78),
            align: Some(Align::Center),
            ..Style::default()
        },
        freeze_columns: 1,
        total: "Total".into(),
        when: vec![(
            "AND(C{row}<DATE(2026,12,20),E{row}=\"open\")".into(),
            Style {
                italic: true,
                ..Style::default()
            },
        )],
        charts: vec![
            Chart {
                title: "Amount & tax".into(),
                labels: 0,
                values: vec![3, 6],
                ..Chart::default()
            },
            Chart {
                kind: ChartKind::Pie,
                title: "Shares".into(),
                labels: 0,
                values: vec![3],
                size: Some((400, 300)),
                ..Chart::default()
            },
        ],
        print: Print {
            paper: Some(Paper::A4),
            landscape: true,
            one_wide: true,
            header: "&LOrders&R&D".into(),
            footer: "&C&P / &N && more".into(),
            ..Print::default()
        },
        ..SheetOptions::from("Orders' list")
    };
    w.sheet(
        orders,
        vec![
            Column::new("Number").format("@"),
            Column::new("Photo"),
            Column::new("Due").when(When::Empty, late.clone()),
            Column::new("Amount")
                .under("Money")
                .currency()
                .total(Total::Sum)
                .when(When::Above("500".into()), late.clone())
                .bars(0x9B_C2E6),
            Column::new("Status")
                .under("Money")
                .choices(["open", "paid"])
                .when(When::Is("open".into()), late.clone())
                .when(When::Contains("ai".into()), Style::default()),
            Column::new("Share")
                .format("0.0%")
                .total(Total::Average)
                .shades(0xF8_696B, 0x63_BE7B),
            Column::new("Tax").decimals(2).total(Total::Most),
            Column::new("Hidden").hidden(),
            Column::new("Note")
                .level(1)
                .wrap()
                .width(30.0)
                .total(Total::Count),
        ],
    )
    .unwrap();
    let blue = png(40, 20, [0, 90, 200]);
    let two = Value::Text("two\nlines");
    let strong = Style {
        bold: true,
        border: Some(Border::Around),
        ..Style::default()
    };
    for n in 0..6_i64 {
        let row = w.next_row();
        assert_eq!(row, n as u64 + 5);
        let number = format!("0{n}");
        let tax = format!("D{row}*0.19");
        let value = format!(
            "{}.{:02}",
            (n * 12_345 * 19) / 10_000,
            (n * 12_345 * 19) / 100 % 100
        );
        let amount = Value::Money(n * 12_345, "EUR");
        let tax_value = Value::Number(&value);
        let values = [
            Value::Text(&number),
            if n < 2 {
                Value::Picture(&blue)
            } else {
                Value::Empty
            },
            if n == 3 {
                Value::Empty
            } else {
                Value::Date(date(2026, 12, 18 + n as i8))
            },
            if n == 1 {
                Value::Noted(&amount, "asked twice\n& answered")
            } else {
                amount
            },
            Value::Text(if n % 2 == 0 { "open" } else { "paid" }),
            Value::Number("0.125"),
            Value::Formula(&tax, &tax_value),
            Value::Int(n),
            if n == 0 {
                Value::Styled(&two, &strong)
            } else {
                Value::Empty
            },
        ];
        if n == 4 {
            let options = RowOptions {
                level: 1,
                height: Some(30.0),
                style: Style {
                    fill: Some(0xEE_EEEE),
                    ..Style::default()
                },
                ..RowOptions::default()
            };
            w.row_with(&options, &values[..5]).unwrap();
        } else {
            w.row(values).unwrap();
        }
    }
    let table = SheetOptions {
        table: true,
        total: "Sum".into(),
        ..SheetOptions::from("Table")
    };
    w.sheet(
        table,
        vec![
            Column::new("Item [m]"),
            Column::new("Pieces #").total(Total::Sum),
        ],
    )
    .unwrap();
    for n in 1..=3 {
        w.row([Value::Text("bolt"), Value::Int(n)]).unwrap();
    }
    let form = SheetOptions {
        protect: true,
        password: Some("password".into()),
        filter: false,
        right_to_left: true,
        ..SheetOptions::from("Form")
    };
    let some = |s: &str| Some(s.to_owned());
    w.sheet(
        form,
        vec![
            Column::new("Item"),
            Column::new("Pieces")
                .input()
                .check(Check::Whole {
                    least: Some(1),
                    most: None,
                })
                .help("whole pieces\nat least one")
                .refusal("No such number of pieces"),
            Column::new("Price")
                .input()
                .decimals(2)
                .check(Check::Number {
                    least: some("0.01"),
                    most: some("1000"),
                }),
            Column::new("From")
                .input()
                .format("mm-dd-yy")
                .check(Check::Day {
                    first: Some(date(2026, 1, 1)),
                    last: None,
                }),
            Column::new("To")
                .input()
                .format("mm-dd-yy")
                .check(Check::Formula("E{row}>=D{row}".into())),
            Column::new("Code")
                .input()
                .check(Check::Length { least: 2, most: 5 }),
            Column::new("Serial")
                .input()
                .check(Check::Unique)
                .when(When::Twice, late),
        ],
    )
    .unwrap();
    w.row(["Bolt"]).unwrap();
    w.sheet(
        "Merged",
        vec![
            Column::new("Order"),
            Column::new("Item"),
            Column::new("Pieces"),
        ],
    )
    .unwrap();
    let order = Value::Text("A-1");
    w.row([Value::Over(&order, 2, 1), "Bolt".into(), Value::Int(1)])
        .unwrap();
    w.row([Value::Empty, "Nut".into(), Value::Int(2)]).unwrap();
    let e = w.row([Value::Over(&order, 1, 4)]).unwrap_err();
    assert_eq!(e.to_string(), "bad_value: covered in row 4, column 0");
    w.row([Value::Over(&order, 1, 3)]).unwrap();
    w.sheet(
        SheetOptions {
            hidden: true,
            ..SheetOptions::from("Out of sight")
        },
        vec![Column::new("x")],
    )
    .unwrap();
    w.finish().unwrap()
}

#[test]
fn one_of_everything() {
    let file = everything();
    let sheet = part(&file, "xl/worksheets/sheet1.xml");
    assert!(
        sheet.contains("<f>SUBTOTAL(109,D5:D10)</f><v>1851.75</v>"),
        "{sheet}"
    );
    if let Ok(folder) = std::env::var("OFFICE_SAMPLES") {
        std::fs::write(format!("{folder}/everything.xlsx"), &file).unwrap();
    }
}

#[test]
fn totals_are_exact() {
    let total = |rows: &[Value<'_>], total: Total| {
        let mut w = Writer::workbook(Vec::new(), &WorkbookOptions::default()).unwrap();
        w.sheet("S", vec![Column::new("a").total(total)]).unwrap();
        for value in rows {
            w.row([*value]).unwrap();
        }
        let sheet = part(&w.finish().unwrap(), "xl/worksheets/sheet1.xml");
        let row = sheet.rsplit_once("<row ").unwrap().1;
        let value = row
            .split_once("<v>")
            .map(|(_, v)| v.split_once('<').unwrap().0.to_owned());
        (row.contains("<f>SUBTOTAL("), value)
    };
    let cents = [
        Value::Number("0.1"),
        Value::Number("0.2"),
        Value::Text("x"),
        Value::Int(-1),
    ];
    let some = |s: &str| (true, Some(s.to_owned()));
    assert_eq!(total(&cents, Total::Sum), some("-0.7"));
    assert_eq!(total(&cents, Total::Average), some("-0.233333333333333"));
    assert_eq!(total(&cents, Total::Count), some("4"));
    assert_eq!(total(&cents, Total::Least), some("-1"));
    assert_eq!(total(&cents, Total::Most), some("0.2"));
    assert_eq!(total(&[Value::Text("x")], Total::Average), (true, None));
    assert_eq!(total(&[Value::Text("x")], Total::Sum), some("0"));
    // Without a row there is nothing to reckon.
    assert_eq!(total(&[], Total::Sum), (false, Some("0".into())));
    let amounts = [Value::Money(105, "EUR"), Value::Money(-5, "EUR")];
    assert_eq!(total(&amounts, Total::Sum), some("1"));
}

#[test]
fn what_excel_would_call_broken_is_not_written() {
    let mut w = Writer::workbook(Vec::new(), &WorkbookOptions::default()).unwrap();
    let table = || SheetOptions {
        table: true,
        ..SheetOptions::from("T")
    };
    let mut wrong = |sheet: SheetOptions, columns: Vec<Column>| {
        w.sheet(sheet, columns).unwrap_err().to_string()
    };
    let two = |a: &str, b: &str| vec![Column::new(a), Column::new(b)];
    assert_eq!(wrong(table(), two("a", "A")), "bad_name: A");
    assert_eq!(wrong(table(), two("a", "")), "bad_name: ");
    let chart = SheetOptions {
        charts: vec![Chart {
            values: vec![2],
            ..Chart::default()
        }],
        ..SheetOptions::from("S")
    };
    assert_eq!(
        wrong(chart, two("a", "b")),
        "bad_value: columns in row 0, column 2"
    );
    let long = "x".repeat(256);
    for column in [
        Column::new("b").help(&*long),
        Column::new("b").when(When::Is(long.clone()), Style::default()),
        Column::new("b").check(Check::Formula("x".repeat(9000))),
    ] {
        assert_eq!(
            wrong("S".into(), vec![Column::new("a"), column]),
            "bad_value: long in row 0, column 1"
        );
    }
    let above = Column::new("a").when(When::Above("1,5".into()), Style::default());
    assert_eq!(
        wrong("S".into(), vec![above]),
        "bad_value: number in row 0, column 0"
    );
    let footer = SheetOptions {
        print: Print {
            footer: long,
            ..Print::default()
        },
        ..SheetOptions::from("S")
    };
    assert_eq!(
        wrong(footer, two("a", "b")),
        "bad_value: long in row 0, column 0"
    );

    w.sheet(
        table(),
        vec![Column::new("a").total(Total::Sum), Column::new("b")],
    )
    .unwrap();
    let seven = Value::Int(7);
    let mut wrong = |row: [Value<'_>; 2]| w.row(row).unwrap_err().to_string();
    assert_eq!(
        wrong([Value::Over(&seven, 2, 1), Value::Empty]),
        "bad_value: covered in row 2, column 0"
    );
    assert_eq!(
        wrong([Value::Empty, Value::Picture(b"BM")]),
        "bad_value: picture in row 2, column 1"
    );
    assert_eq!(
        wrong([Value::Empty, Value::Formula("=", &seven)]),
        "bad_value: long in row 2, column 1"
    );
    w.row([Value::Money(1, "EUR"), Value::Empty]).unwrap();
    let e = w.row([Value::Money(1, "USD"), Value::Empty]).unwrap_err();
    assert_eq!(e.to_string(), "bad_value: currency in row 3, column 0");
    // What went wrong left nothing behind.
    w.sheet("S", two("a", "b")).unwrap();
    let e = w
        .row([Value::Over(&seven, 3, 2), Value::Int(1)])
        .unwrap_err();
    assert_eq!(e.to_string(), "bad_value: covered in row 2, column 1");
    w.row([Value::Int(1), Value::Int(2)]).unwrap();
    let sheet = part(&w.finish().unwrap(), "xl/worksheets/sheet2.xml");
    assert!(!sheet.contains("mergeCell"), "{sheet}");

    let mut w = Writer::workbook(Vec::new(), &WorkbookOptions::default()).unwrap();
    let hidden = SheetOptions {
        hidden: true,
        ..SheetOptions::from("S")
    };
    w.sheet(hidden, two("a", "b")).unwrap();
    assert_eq!(w.finish().unwrap_err().code(), "no_sheet");
}

#[test]
fn there_are_only_so_many_looks() {
    let mut w = Writer::workbook(Vec::new(), &WorkbookOptions::default()).unwrap();
    w.sheet("S", vec![Column::new("a")]).unwrap();
    let mut last = Ok(());
    for n in 0..64_000 {
        let style = Style {
            fill: Some(n),
            ..Style::default()
        };
        last = w.row([Value::Styled(&Value::Int(1), &style)]);
        if last.is_err() {
            break;
        }
    }
    let e = last.unwrap_err();
    assert!(e.to_string().starts_with("bad_value: styles"), "{e}");
    w.row([Value::Int(1)]).unwrap();
}

/// A CSV file has the values, whatever is said around them.
#[test]
fn a_text_file_has_only_the_values() {
    let mut w = Writer::csv(Vec::new(), &office::CsvOptions::default()).unwrap();
    assert_eq!(w.next_row(), 0);
    let sheet = SheetOptions {
        titles: vec!["x".into()],
        ..SheetOptions::from("S")
    };
    w.sheet(
        sheet,
        vec![Column::new("a").total(Total::Sum), Column::new("b")],
    )
    .unwrap();
    assert_eq!(w.next_row(), 2);
    let (six, style) = (
        Value::Int(6),
        Style {
            bold: true,
            ..Style::default()
        },
    );
    let noted = Value::Noted(&six, "note");
    let options = RowOptions {
        level: 2,
        ..RowOptions::default()
    };
    w.row_with(
        &options,
        [Value::Styled(&noted, &style), Value::Formula("A1", &six)],
    )
    .unwrap();
    w.row([Value::Picture(b"x"), Value::Over(&six, 2, 2)])
        .unwrap();
    let text = String::from_utf8(w.finish().unwrap()).unwrap();
    assert_eq!(text, "\u{FEFF}a,b\r\n6,6\r\n,6\r\n");
}

#[test]
fn every_kind_of_chart_is_drawn() {
    let mut w = Writer::workbook(Vec::new(), &WorkbookOptions::default()).unwrap();
    let kinds = [
        ChartKind::Columns,
        ChartKind::Bars,
        ChartKind::Lines,
        ChartKind::Areas,
        ChartKind::Pie,
    ];
    let mut charts = Vec::new();
    for (n, kind) in kinds.into_iter().enumerate() {
        for stacked in [false, true] {
            charts.push(Chart {
                kind,
                title: format!("{kind:?} {stacked}"),
                values: vec![1, 2],
                stacked,
                at: Some((1 + n as u32 * 12, 4 + usize::from(stacked) * 6)),
                size: Some((360, 220)),
                ..Chart::default()
            });
        }
    }
    let sheet = SheetOptions {
        charts,
        ..SheetOptions::from("All")
    };
    w.sheet(
        sheet,
        vec![Column::new("Day"), Column::new("In"), Column::new("Out")],
    )
    .unwrap();
    for n in 1..=5_i8 {
        w.row([
            Value::Date(date(2026, 1, n)),
            Value::Int(i64::from(n) * 3),
            Value::Int(20 - i64::from(n) * 2),
        ])
        .unwrap();
    }
    let file = w.finish().unwrap();
    assert!(part(&file, "xl/charts/chart3.xml").contains("<c:barDir val=\"bar\"/>"));
    assert!(part(&file, "xl/charts/chart1.xml").contains("<c:cat><c:numRef><c:f>'All'!$A$2:$A$6"));
    assert!(part(&file, "xl/charts/chart1.xml").contains("formatCode=\"yyyy-mm-dd\""));
    if let Ok(folder) = std::env::var("OFFICE_SAMPLES") {
        std::fs::write(format!("{folder}/charts.xlsx"), &file).unwrap();
    }
}
