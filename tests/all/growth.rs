//! Eight times the file, about eight times the time: whatever a file or a caller can have many of.

use std::time::{Duration, Instant};

use office::{Column, Style, Value, WorkbookOptions, Writer};

const TIMES: usize = 8;
/// What takes less than this is quick enough, whatever its growth.
const QUICK: Duration = Duration::from_millis(60);
/// A straight line gives 8, a square 64.
const STEEP: f64 = 22.0;
/// Above this it is steep without a doubt. Between the two a third size tells, `MORE` times as large as the large one, for which a
/// straight line gives 4 and a square 16: memory that no longer fits the processor's cache costs some, but only once.
const SURE: f64 = 32.0;
const MORE: usize = 4;
const STEEP_AGAIN: f64 = 8.0;

/// The least of some tries: other programs only make it longer.
fn took(tries: usize, run: &dyn Fn(usize), size: usize) -> Duration {
    let once = || {
        let from = Instant::now();
        run(size);
        from.elapsed()
    };
    (0..tries).map(|_| once()).min().unwrap()
}

/// `run` makes and does something of a size; `small` is the first that is tried.
fn grows(what: &str, small: usize, run: &dyn Fn(usize)) {
    let large = small * TIMES;
    let far = took(1, run, large);
    if far < QUICK {
        return;
    }
    let ratio = |a: Duration, b: Duration| a.as_secs_f64() / b.as_secs_f64().max(1e-6);
    let near = took(3, run, small);
    if ratio(far, near) < STEEP {
        return;
    }
    let far = far.min(took(2, run, large));
    let first = ratio(far, near);
    if first < STEEP {
        return;
    }
    let again = if first < SURE {
        ratio(took(1, run, large * MORE), far)
    } else {
        f64::INFINITY
    };
    assert!(
        again < STEEP_AGAIN,
        "{what}: {small} in {near:?}, {large} in {far:?}: {first:.0} times, and then {again:.0} times"
    );
}

fn many(n: usize, each: impl Fn(usize) -> String) -> String {
    (0..n).map(each).collect()
}

fn workbook() -> Writer<Vec<u8>> {
    Writer::workbook(Vec::new(), &WorkbookOptions::default()).unwrap()
}

#[test]
fn what_a_workbook_is_written_of() {
    grows("looks", 1_000, &|n| {
        let mut w = workbook();
        w.sheet("S", vec![Column::new("a")]).unwrap();
        for n in 0..n {
            let style = Style {
                color: Some(n as u32),
                fill: Some(n as u32 + 1),
                ..Style::default()
            };
            w.row([Value::Styled(&Value::Int(1), &style)]).unwrap();
        }
        w.finish().unwrap();
    });
    grows("formats", 1_000, &|n| {
        let mut w = workbook();
        w.sheet("S", vec![Column::new("a")]).unwrap();
        for n in 0..n {
            let style = Style {
                format: Some(format!("0\"{n}\"")),
                ..Style::default()
            };
            w.row([Value::Styled(&Value::Int(1), &style)]).unwrap();
        }
        w.finish().unwrap();
    });
    grows("pictures", 500, &|n| {
        let mut w = workbook();
        w.sheet("S", vec![Column::new("a")]).unwrap();
        for n in 0..n {
            let mut png = crate::common::png(20, 10);
            png.extend((n as u32).to_le_bytes());
            w.row([Value::Picture(&png)]).unwrap();
        }
        w.finish().unwrap();
    });
    grows("sheets with choices", 100, &|n| {
        let mut w = workbook();
        for n in 0..n {
            let column = Column::new("a").choices([format!("c{n}")]);
            w.sheet(&format!("S{n}"), vec![column]).unwrap();
            w.row([Value::Text("c")]).unwrap();
        }
        w.finish().unwrap();
    });
}

#[cfg(feature = "edit")]
mod edit {
    use super::*;
    use crate::common::{book, open_edit};

    #[test]
    fn what_a_workbook_is_changed_by() {
        let rows = |n| {
            many(n, |n| {
                format!("<row r=\"{0}\"><c r=\"A{0}\"><v>1</v></c></row>", n + 1)
            })
        };
        grows("looks", 1_000, &|n| {
            let mut edit = open_edit(book(&rows(n), ""));
            for n in 0..n {
                let style = Style {
                    color: Some(n as u32),
                    ..Style::default()
                };
                edit.mark("S", n as u32 + 1, 0, &style, None).unwrap();
            }
            edit.save(Vec::new()).unwrap();
        });
        grows("notes and links", 1_000, &|n| {
            let mut edit = open_edit(book(&rows(n), ""));
            for n in 0..n {
                // From the last to the first, which is the hardest to keep in order.
                let row = (n * 7_919 % 1_048_576) as u32 + 1;
                let to = format!("https://example.com/{n}");
                edit.mark("S", row, 1, &Style::default(), Some("x"))
                    .unwrap();
                edit.set("S", row, 2, Value::Link("x", &to)).unwrap();
            }
            edit.save(Vec::new()).unwrap();
        });
        grows("merged cells and arrays", 500, &|n| {
            let rows = many(n, |n| {
                format!(
                    "<row r=\"{0}\"><c r=\"F{0}\"><f t=\"array\" ref=\"F{0}:G{0}\">1</f></c></row>",
                    n + 1
                )
            });
            let merged = many(n, |n| format!("<mergeCell ref=\"A{0}:B{0}\"/>", n + 1));
            let file = crate::common::sheet(&format!(
                "<sheetData>{rows}</sheetData><mergeCells>{merged}</mergeCells>"
            ));
            let mut edit = open_edit(file);
            for n in 0..n as u32 {
                edit.set("S", n + 1, 0, Value::Int(1)).unwrap();
                assert!(edit.set("S", n + 1, 1, Value::Int(1)).is_err());
                assert!(edit.set("S", n + 1, 6, Value::Int(1)).is_err());
            }
            edit.save(Vec::new()).unwrap();
        });
        grows("formulas that shared one", 1_000, &|n| {
            let long = "+B1".repeat(20);
            let rows = many(n, |n| match n {
                0 => format!(
                    "<row r=\"1\"><c r=\"A1\"><f t=\"shared\" si=\"0\" ref=\"A1:A{0}\">1{long}</f></c></row>",
                    90_000
                ),
                n => format!(
                    "<row r=\"{0}\"><c r=\"A{0}\"><f t=\"shared\" si=\"0\"/></c></row>",
                    n + 1
                ),
            });
            let mut edit = open_edit(book(&rows, ""));
            edit.set("S", 1, 0, Value::Int(1)).unwrap();
            edit.save(Vec::new()).unwrap();
        });
    }
}

#[cfg(feature = "template")]
mod template {
    use office::{Data, Fields, List, Record, Template, TemplateOptions};

    use super::*;
    use crate::common::{book, word};

    fn opened(file: &[u8]) -> Template {
        let options = TemplateOptions {
            unpacked: 1 << 30,
            ..TemplateOptions::default()
        };
        Template::open(file, &options).unwrap()
    }

    /// Everything that is done with a template, if it can be: what is wrong with it must not take long either.
    fn all(file: &[u8], data: &Record<'_>) {
        let template = opened(file);
        template.fields();
        template.check(&Fields::new());
        let filled = template.fill(data, Vec::new());
        assert_eq!(filled.is_ok(), template.problems().is_empty());
    }

    fn lines(name: &'static str, n: usize) -> Record<'static> {
        let mut list = List::new(["v"]);
        for n in 0..n {
            list.push([Data::Value("1".into(), Value::Int(n as i64))]);
        }
        let mut data = Record::new();
        data.set(name, list);
        data
    }

    fn paragraphs(n: usize, each: impl Fn(usize) -> String) -> Vec<u8> {
        word(&many(n, |n| {
            format!("<w:p><w:r><w:t>{}</w:t></w:r></w:p>", each(n))
        }))
    }

    fn cells(n: usize, each: impl Fn(usize) -> String) -> Vec<u8> {
        let row = |n| {
            format!(
                "<row r=\"{0}\"><c r=\"A{0}\" t=\"inlineStr\"><is><t>{1}</t></is></c></row>",
                n + 1,
                each(n)
            )
        };
        book(&many(n, row), "")
    }

    #[test]
    fn marks_of_a_document() {
        let one = |text: String| word(&format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>"));
        let data = lines("a", 1);
        for (what, small, text) in [
            ("lists in a paragraph", 1_000, "{{#a}}"),
            ("lists and their ends", 1_000, "{{#a}}{{v}}{{/a}}"),
            ("fields", 2_000, "{{v}}"),
            ("ends", 2_000, "{{/a}}"),
            ("unfinished", 4_000, "{{x"),
            ("brackets", 4_000, "{{"),
        ] {
            grows(what, small, &|n| all(&one(text.repeat(n)), &data));
            grows(what, small, &|n| {
                all(&paragraphs(n, |_| text.to_owned()), &data)
            });
            grows(what, small, &|n| all(&cells(n, |_| text.to_owned()), &data));
        }
        grows("different fields", 4_000, &|n| {
            all(&paragraphs(n, |n| format!("{{{{f{n}}}}}")), &data);
        });
        grows("different fields in one list", 2_000, &|n| {
            let fields = many(n, |n| format!("{{{{f{n}}}}}"));
            all(&one(format!("{{{{#a}}}}{fields}{{{{/a}}}}")), &data);
        });
        grows("different fields of cells", 4_000, &|n| {
            all(&cells(n, |n| format!("{{{{f{n}}}}}")), &data);
        });
        grows("marks in pieces", 500, &|n| {
            let run = |c| format!("<w:r><w:t>{c}</w:t></w:r>");
            let mark: String = "{{v}}".chars().map(run).collect();
            all(&word(&format!("<w:p>{}</w:p>", mark.repeat(n))), &data);
        });
        grows("a mark in many pieces", 4_000, &|n| {
            let runs = "<w:r><w:t>a</w:t></w:r>".repeat(n);
            all(
                &word(&format!(
                    "<w:p><w:r><w:t>{{{{</w:t></w:r>{runs}<w:r><w:t>}}}}</w:t></w:r></w:p>"
                )),
                &data,
            );
        });
    }

    #[test]
    fn values_of_a_record() {
        grows("names", 4_000, &|n| {
            let mut data = Record::new();
            for n in 0..n {
                data.set(format!("f{n}"), "x");
            }
        });
        grows("names of a line", 4_000, &|n| {
            let mut list = List::new((0..n).map(|n| format!("f{n}")));
            list.push((0..n).map(|_| "x"));
        });
        grows("fields that are known", 4_000, &|n| {
            let mut fields = Fields::new();
            for n in 0..n {
                fields = fields.with(format!("f{n}"), office::Field::Text);
            }
            let template = opened(&cells(n, |n| format!("{{{{f{n}}}}}")));
            assert_eq!(template.check(&fields), []);
        });
    }

    #[test]
    fn rows_of_a_sheet() {
        let row = |n: usize, cells: &str| format!("<row r=\"{n}\">{cells}</row>");
        let text = |at: &str, text: &str| {
            format!("<c r=\"{at}\" t=\"inlineStr\"><is><t>{text}</t></is></c>")
        };
        grows("formulas below a list", 500, &|n| {
            let mut rows = row(
                1,
                &[
                    text("A1", "{{#a}}"),
                    text("B1", "{{v}}"),
                    text("C1", "{{/a}}"),
                ]
                .concat(),
            );
            for n in 0..n {
                let n = n + 2;
                rows += &row(n, &format!("<c r=\"B{n}\"><f>SUM(B1:B1)+A{n}</f></c>"));
            }
            all(&book(&rows, ""), &lines("a", n));
        });
        grows("formulas in a list", 2_000, &|n| {
            let formula = "<c r=\"D1\"><f>B1*2</f></c><c r=\"E1\"><f>SUM(B$1:B1)</f></c><c r=\"F1\"><f>SUM(B$1:B$1)</f></c>";
            let rows = row(
                1,
                &[
                    &text("A1", "{{#a}}"),
                    &text("B1", "{{v}}"),
                    &text("C1", "{{/a}}"),
                    formula,
                ]
                .concat(),
            );
            all(&book(&rows, ""), &lines("a", n));
        });
        grows("lists one behind the other", 500, &|n| {
            let one = |n: usize| {
                let n = n + 1;
                row(
                    n,
                    &[
                        text(&format!("A{n}"), "{{#a}}{{v}}"),
                        text(&format!("B{n}"), "{{/a}}"),
                        format!("<c r=\"C{n}\"><f>SUM(A1:A{n})</f></c>"),
                    ]
                    .concat(),
                )
            };
            all(&book(&many(n, one), ""), &lines("a", 2));
        });
        grows("conditions within a cell", 2_000, &|n| {
            let mut data = Record::new();
            data.set("x", "1");
            all(&cells(n, |_| "{{x}} {{?x}}y{{/x}}".to_owned()), &data);
        });
        grows("merged cells of a list", 1_000, &|n| {
            let mut rows = row(
                1,
                &[text("A1", "{{#a}}"), text("C1", "{{v}}{{/a}}")].concat(),
            );
            rows += &row(2, "");
            let merged = many(n, |n| format!("<mergeCell ref=\"A{0}:B{0}\"/>", n + 1));
            let file = crate::common::sheet(&format!(
                "<sheetData>{rows}</sheetData><mergeCells>{merged}</mergeCells>"
            ));
            all(&file, &lines("a", n));
        });
    }
}

#[test]
fn what_is_read() {
    let read = |file: Vec<u8>| {
        let options = office::ReadOptions {
            formulas: true,
            repeat_merged: true,
            ..crate::common::bare()
        };
        crate::common::read(file, &options).unwrap();
    };
    grows("merged cells", 2_000, &|n| {
        let rows = many(n, |n| {
            format!("<row r=\"{0}\"><c r=\"A{0}\"><v>1</v></c></row>", n + 1)
        });
        let merged = many(n, |n| format!("<mergeCell ref=\"A{0}:B{0}\"/>", n + 1));
        read(crate::common::sheet(&format!(
            "<sheetData>{rows}</sheetData><mergeCells>{merged}</mergeCells>"
        )));
    });
    grows("shared formulas", 1_000, &|n| {
        let rows = many(n, |n| {
            format!(
                "<row r=\"{0}\"><c r=\"A{0}\"><f t=\"shared\" si=\"{n}\" ref=\"A{0}:B{0}\">B{0}</f></c><c r=\"B{0}\"><f t=\"shared\" si=\"{n}\"/></c></row>",
                n + 1
            )
        });
        read(crate::common::book(&rows, ""));
    });
    grows("prefixes that are said again", 2_000, &|n| {
        let rows = many(n, |n| {
            format!(
                "<row r=\"{0}\" xmlns:p{0}=\"u:{0}\"><p{0}:c r=\"A{0}\"/><c r=\"A{0}\"><v>1</v></c></row>",
                n + 1
            )
        });
        read(crate::common::book(&rows, ""));
    });
}
