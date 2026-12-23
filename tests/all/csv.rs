use office::{Csv, CsvOptions, Header, Limits, ReadOptions, Source, Writer};

use crate::common::{bare, data, open, read};

fn with(csv: Csv) -> ReadOptions {
    ReadOptions { csv, ..bare() }
}

/// Files in 25 encodings whose rows Python read when told how they are written.
#[test]
fn how_a_file_is_written_is_found_out() {
    let cases: serde_json::Value = serde_json::from_slice(&data("csv/detect.json")).unwrap();
    let mut wrong = Vec::new();
    for case in cases.as_array().unwrap() {
        let file = case["file"].as_str().unwrap();
        let mut reader = open(data(&format!("csv/{file}")), &bare()).unwrap();
        let Source::Csv {
            encoding,
            delimiter,
        } = reader.source()
        else {
            panic!("{file}")
        };
        let want = (
            case["encoding"].as_str().unwrap(),
            case["delimiter"].as_str().unwrap(),
        );
        if !encoding.eq_ignore_ascii_case(want.0) || char::from(delimiter).to_string() != want.1 {
            wrong.push(format!(
                "{file} {want:?}: {encoding} {:?}",
                char::from(delimiter)
            ));
            continue;
        }
        for (n, row) in case["rows"].as_array().into_iter().flatten().enumerate() {
            let got = reader.next().unwrap().expect("a row");
            for (column, cell) in row.as_array().unwrap().iter().enumerate() {
                assert_eq!(
                    got.get(column).text(),
                    cell.as_str().unwrap(),
                    "{file} row {n}"
                );
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// RFC 4180 section 2, and what programs write besides.
#[test]
fn rows_are_split_as_people_mean_it() {
    for (text, rows) in [
        (
            "aaa,bbb\r\nzzz,yyy\r\n",
            &["1: 'aaa | 'bbb", "2: 'zzz | 'yyy"][..],
        ),
        ("aaa,bbb\r\nzzz,yyy", &["1: 'aaa | 'bbb", "2: 'zzz | 'yyy"]),
        (
            "\"aaa\",\"b\r\nbb\",\"c,c\"\r\nz,y,x",
            &["1: 'aaa | 'b\r\nbb | 'c,c", "2: 'z | 'y | 'x"],
        ),
        ("\"a\"\"b\",c\n", &["1: 'a\"b | 'c"]),
        ("a\"b,c\"\n", &["1: 'a\"b | 'c\""]),
        ("\"a\"b,c\n", &["1: 'ab | 'c"]),
        ("a,b\rc,d\r", &["1: 'a | 'b", "2: 'c | 'd"]),
        ("a,b\n\n,\nc\n", &["1: 'a | 'b", "4: 'c"]),
        (" a ,,b,,\n", &["1: ' a  | - | 'b"]),
        ("sep=;\r\na;b,c\r\n", &["1: 'a | 'b,c"]),
        ("PK,name\n1,x\n", &["1: 'PK | 'name", "2: '1 | 'x"]),
        ("", &[]),
    ] {
        assert_eq!(read(text.into(), &bare()).unwrap(), rows, "{text:?}");
    }
}

#[test]
fn what_is_said_of_a_file_counts() {
    let options = with(Csv {
        delimiter: Some(b'|'),
        escape: Some(b'\\'),
        quote: Some(b'\''),
        ..Csv::default()
    });
    let got = read(b"'a\\'b'|\"c\"\n".into(), &options).unwrap();
    assert_eq!(got, ["1: 'a'b | '\"c\""]);
    // Letters whose second byte is | or \.
    let sjis = b"\x95\x69\x96\xBC|\x90\xE0\x96\xBE\n\x83\x5C\x81\x5B\x83\x58|\x95\x5C\x8E\xA6\n";
    let options = with(Csv {
        encoding: Some("shift_jis".into()),
        delimiter: Some(b'|'),
        ..Csv::default()
    });
    assert_eq!(
        read(sjis.into(), &options).unwrap(),
        ["1: '品名 | '説明", "2: 'ソース | '表示"]
    );
    let options = with(Csv {
        encoding: Some("klingon".into()),
        ..Csv::default()
    });
    assert_eq!(
        read(b"a".into(), &options).unwrap_err(),
        "unknown_encoding: klingon"
    );
}

#[test]
fn a_file_that_is_broken_says_where() {
    let mut text = "名字,部门\n".repeat(4000).into_bytes();
    text.extend(b"a,\xFF\n");
    assert_eq!(
        read(text.clone(), &bare()).unwrap_err(),
        "bad_text: line 4001"
    );
    let options = with(Csv {
        lossy: true,
        ..Csv::default()
    });
    assert_eq!(
        read(text, &options).unwrap().last().unwrap(),
        "4001: 'a | '\u{FFFD}"
    );
    let open = "a\nb,\"c\nd\n";
    assert_eq!(
        read(open.into(), &bare()).unwrap_err(),
        "open_quote: line 2"
    );
    assert_eq!(
        read(b"\0\x01\x02\0\0\x05".into(), &bare()).unwrap_err(),
        "wrong_kind: Other"
    );
    // UTF-8 that is cut in the middle of its last letter.
    let cut = &"名字很长的一个文件，不是别的\n".repeat(2).into_bytes()[..80];
    assert!(
        read(cut.into(), &bare())
            .unwrap_err()
            .starts_with("bad_text")
    );
}

#[test]
fn lines_and_rows_are_counted_apart() {
    let mut reader = open(b"a,b\n\"x\ny\",1\n\nz,2\n".into(), &ReadOptions::default()).unwrap();
    assert_eq!(reader.header(), ["a", "b"]);
    assert_eq!((reader.column("b"), reader.column("c")), (Some(1), None));
    let mut at = Vec::new();
    while let Some(row) = reader.next().unwrap() {
        at.push((row.number(), row.line()));
    }
    assert_eq!(at, [(2, 2), (4, 5)]);
    // And once more from the beginning.
    reader.sheet(&office::Pick::First, Header::At(2)).unwrap();
    assert_eq!(reader.header(), ["x\ny", "1"]);
    assert_eq!(reader.next().unwrap().unwrap().line(), 5);
    assert!(reader.sheet(&office::Pick::At(1), Header::None).is_err());
}

#[test]
fn a_file_has_limits() {
    let limits = |limits| ReadOptions { limits, ..bare() };
    let most = Limits::default();
    let rows = limits(Limits { rows: 2, ..most });
    assert_eq!(read(b"a\nb\n\n".into(), &rows).unwrap().len(), 2);
    assert_eq!(
        read(b"a\nb\nc\n".into(), &rows).unwrap_err(),
        "too_large: rows"
    );
    let columns = limits(Limits { columns: 2, ..most });
    assert_eq!(read(b"a,b,,,\n".into(), &columns).unwrap(), ["1: 'a | 'b"]);
    assert_eq!(
        read(b"a,b,c\n".into(), &columns).unwrap_err(),
        "too_large: columns"
    );
    let cell = limits(Limits {
        cell: 1 << 16,
        ..most
    });
    assert!(read("x".repeat(1 << 16).into(), &cell).is_ok());
    assert_eq!(
        read("x".repeat((1 << 16) + 1).into(), &cell).unwrap_err(),
        "too_large: cell"
    );
    let bytes = limits(Limits {
        unpacked: 100,
        ..most
    });
    assert_eq!(
        read("x\n".repeat(51).into(), &bytes).unwrap_err(),
        "too_large: unpacked"
    );
}

/// Whatever the size of the pieces a file is read in.
#[test]
fn nothing_is_lost_between_pieces() {
    let mut text = String::new();
    let mut want = Vec::new();
    for n in 0..9000 {
        let cell = format!(
            "第{n}行 \"{}\"\r\n{}",
            "é".repeat(n % 7),
            "x".repeat(n % 41)
        );
        text.push_str(&format!("{n},\"{}\"\r\n", cell.replace('"', "\"\"")));
        want.push(format!("{}: '{n} | '{cell}", n + 1));
    }
    assert_eq!(read(text.clone().into(), &bare()).unwrap(), want);
    let wide: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    assert_eq!(read(wide, &bare()).unwrap(), want);
}

fn written(options: &CsvOptions, rows: &[&[&str]]) -> Result<Vec<u8>, String> {
    let mut writer = Writer::csv(Vec::new(), options).map_err(|e| e.to_string())?;
    let columns = vec![office::Column::new("a"), office::Column::new("b;c")];
    writer.sheet("", columns).map_err(|e| e.to_string())?;
    for row in rows {
        writer.row(row.iter().copied()).map_err(|e| e.to_string())?;
    }
    writer.finish().map_err(|e| e.to_string())
}

#[test]
fn a_file_is_written_as_spreadsheets_want_it() {
    let usual = CsvOptions::default();
    let got = written(&usual, &[&["=1+1", "say \"hi\"\n"], &["中文"], &[]]).unwrap();
    assert_eq!(
        String::from_utf8(got).unwrap(),
        "\u{FEFF}a,b;c\r\n'=1+1,\"say \"\"hi\"\"\n\"\r\n中文,\r\n,\r\n"
    );
    let other = CsvOptions {
        delimiter: b';',
        encoding: "gbk".into(),
        guard: false,
        ..usual.clone()
    };
    assert_eq!(
        written(&other, &[&["=1", "中"]]).unwrap(),
        b"a;\"b;c\"\r\n=1;\xD6\xD0\r\n"
    );
    let latin = CsvOptions {
        encoding: "windows-1252".into(),
        ..usual.clone()
    };
    assert_eq!(
        written(&latin, &[&["é", "é,中"]]).unwrap_err(),
        "bad_value: character in row 2, column 1"
    );
    let none = CsvOptions {
        encoding: "utf-16le".into(),
        ..usual.clone()
    };
    assert_eq!(
        written(&none, &[]).unwrap_err(),
        "unknown_encoding: utf-16le"
    );
    assert_eq!(
        written(&usual, &[&["1", "2", "3"]]).unwrap_err(),
        "bad_value: columns in row 2, column 2"
    );
}

/// People write more than the header says: nothing of it is lost but what is only space.
#[test]
fn cells_beyond_the_header_are_there() {
    let file = std::io::Cursor::new("a;b\n1;2;three\n4;5; \n");
    let mut table = office::Reader::open(file, &office::ReadOptions::default()).unwrap();
    let row = table.next().unwrap().unwrap();
    assert_eq!((row.len(), row.get(2)), (3, office::Cell::Text("three")));
    let row = table.next().unwrap().unwrap();
    assert_eq!((row.len(), row.get(2)), (2, office::Cell::Empty));
}

#[test]
fn a_file_is_written_as_a_country_reads_it() {
    let write = |options: &CsvOptions| {
        let mut w = Writer::csv(Vec::new(), options).unwrap();
        w.sheet(
            "S",
            vec![office::Column::new("a"), office::Column::new("b")],
        )
        .unwrap();
        w.row([
            office::Value::Money(-123_450, "EUR"),
            office::Value::Number("0.5"),
        ])
        .unwrap();
        w.row([office::Value::Int(7), office::Value::Text("x,=1")])
            .unwrap();
        w.row(["＝1", "\n=2"]).unwrap();
        String::from_utf8(w.finish().unwrap()).unwrap()
    };
    let german = CsvOptions {
        delimiter: b';',
        decimal: b',',
        mark: false,
        ..CsvOptions::default()
    };
    assert_eq!(
        write(&german),
        "a;b\r\n-1234,50;0,5\r\n7;\"x,=1\"\r\n'＝1;\"'\n=2\"\r\n"
    );
    let odd = CsvOptions {
        delimiter: b',',
        ..german.clone()
    };
    assert!(write(&odd).contains("\"-1234,50\",\"0,5\"\r\n"));
    let all = CsvOptions {
        quote_all: true,
        ..german
    };
    assert!(write(&all).starts_with("\"a\";\"b\"\r\n\"-1234,50\";\"0,5\"\r\n\"7\";\"x,=1\"\r\n"));
}

/// Spreadsheets drop control characters, and reckon what is behind them.
#[test]
fn no_control_character_hides_a_formula() {
    let options = CsvOptions {
        mark: false,
        ..CsvOptions::default()
    };
    for hidden in [
        "\0=1+1",
        "\u{1}=1+1",
        "\u{b}\0@x",
        "\u{7f}+1",
        "\u{85}-1",
        "\t=1",
        "\r=1",
    ] {
        let got = String::from_utf8(written(&options, &[&[hidden]]).unwrap()).unwrap();
        let cell = got.split_once("\r\n").unwrap().1;
        assert!(
            cell.trim_start_matches('"')
                .starts_with(&format!("'{hidden}")),
            "{got:?}"
        );
    }
}

/// A character that a cell itself may be made of cannot part them.
#[test]
fn a_file_is_not_parted_by_what_is_in_its_cells() {
    for (delimiter, decimal, wrong) in [
        (b'"', b'.', "delimiter"),
        (b'\n', b'.', "delimiter"),
        (b'1', b'.', "delimiter"),
        (0xE9, b'.', "delimiter"),
        (b',', b'0', "decimal"),
    ] {
        let options = CsvOptions {
            delimiter,
            decimal,
            ..CsvOptions::default()
        };
        assert_eq!(
            written(&options, &[]).unwrap_err(),
            format!("bad_option: {wrong}")
        );
    }
    for (csv, wrong) in [
        (
            Csv {
                delimiter: Some(b'"'),
                ..Csv::default()
            },
            "delimiter",
        ),
        (
            Csv {
                delimiter: Some(b'\n'),
                ..Csv::default()
            },
            "delimiter",
        ),
        (
            Csv {
                quote: Some(b'a'),
                ..Csv::default()
            },
            "quote",
        ),
        (
            Csv {
                escape: Some(0xE9),
                ..Csv::default()
            },
            "escape",
        ),
    ] {
        assert_eq!(
            read(b"a,b".to_vec(), &with(csv)).unwrap_err(),
            format!("bad_option: {wrong}")
        );
    }
}
