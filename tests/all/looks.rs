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
