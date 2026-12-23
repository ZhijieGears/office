//! Things in things, a hundred thousand deep: refused where they are read, in a thread with little room for the calls that go into
//! one another. A stack that runs over ends the whole program, and nothing can catch that.

/// A quarter of what a thread of Rust has; half of it without optimising, where every call takes several times as much.
const LITTLE: usize = if cfg!(debug_assertions) {
    1 << 20
} else {
    512 << 10
};

/// Runs something in a thread with a small stack; gives what came of it.
fn narrow<T: Send + 'static>(run: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new()
        .stack_size(LITTLE)
        .spawn(run)
        .unwrap()
        .join()
        .unwrap()
}

/// `open` so often, `middle`, and `close` as often.
fn nest(open: &str, middle: &str, close: &str, times: usize) -> String {
    format!("{}{middle}{}", open.repeat(times), close.repeat(times))
}

/// Everything there is for a file, one after the other.
fn every_door(file: Vec<u8>) {
    let options = office::ReadOptions {
        formulas: true,
        repeat_merged: true,
        ..crate::common::bare()
    };
    let _ = office::kind(std::io::Cursor::new(&file));
    let _ = crate::common::read(file.clone(), &options);
    #[cfg(feature = "document")]
    if let Ok(document) =
        office::document::Document::read(&file, &office::document::DocumentOptions::default())
    {
        assert!(document.text().len() + document.markdown().len() > 0);
    }
    #[cfg(feature = "edit")]
    if let Ok(mut book) = office::Edit::open(file.clone(), 1 << 28) {
        let _ = book.set("S", 1, 0, office::Value::Int(1));
        let _ = book.save(Vec::new());
    }
    #[cfg(feature = "template")]
    if let Ok(template) = office::Template::open(&file, &office::TemplateOptions::default()) {
        template.fields();
        template.check(&office::Fields::new());
        let mut list = office::List::new(["b"]);
        list.push(["x"]);
        let mut data = office::Record::new();
        data.set("a", list);
        let _ = template.fill(&data, Vec::new());
    }
}

/// How deep: far beyond any limit, near the limits of the elements, and below them.
const DEEP: [usize; 6] = [100_000, 450, 390, 190, 60, 30];

#[cfg(any(feature = "document", feature = "template"))]
mod word {
    use super::*;
    use crate::common::word;

    fn p(text: &str) -> String {
        format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>")
    }

    #[test]
    fn elements_of_a_document_in_one_another() {
        for (open, middle, close) in [
            ("<w:tbl><w:tr><w:tc>", "<w:p/>", "</w:tc></w:tr></w:tbl>"),
            ("<w:sdt><w:sdtContent>", "<w:p/>", "</w:sdtContent></w:sdt>"),
            ("<w:ins>", "<w:p/>", "</w:ins>"),
            (
                "<mc:AlternateContent><mc:Fallback>",
                "<w:p/>",
                "</mc:Fallback></mc:AlternateContent>",
            ),
            ("<w:hyperlink>", "<w:r/>", "</w:hyperlink>"),
            (
                "<w:r><w:pict><w:txbxContent><w:p>",
                "",
                "</w:p></w:txbxContent></w:pict></w:r>",
            ),
            (
                "<m:oMath><m:f><m:num>",
                "<m:t>1</m:t>",
                "</m:num></m:f></m:oMath>",
            ),
            (
                "<w:r><w:ruby><w:rubyBase>",
                "",
                "</w:rubyBase></w:ruby></w:r>",
            ),
        ] {
            for deep in DEEP {
                let inside = nest(open, middle, close, deep);
                for body in [inside.clone(), format!("<w:p>{inside}</w:p>{}", p("{{a}}"))] {
                    let file = word(&body);
                    narrow(move || every_door(file));
                }
            }
        }
    }

    #[test]
    #[cfg(feature = "template")]
    fn sections_of_a_document_in_one_another() {
        use office::{Fault, Fields, Record, Template, TemplateOptions};
        let row = |mark: &str| format!("<w:tr><w:tc>{}</w:tc><w:tc><w:p/></w:tc></w:tr>", p(mark));
        for times in [20_000, 33] {
            let bodies = [
                nest(&p("{{?a}}"), &p("x"), &p("{{/a}}"), times),
                p(&nest("{{#a}}", "x", "{{/a}}", times)),
                format!(
                    "<w:tbl>{}</w:tbl>",
                    nest(&row("{{^a}}"), &row("x"), &row("{{/a}}"), times)
                ),
                p("{{#a}}").repeat(times),
                p("{{/a}}").repeat(times),
            ];
            for (n, body) in bodies.into_iter().enumerate() {
                let file = word(&body);
                narrow(move || {
                    let template = Template::open(&file, &TemplateOptions::default()).unwrap();
                    let problems = template.problems();
                    let deep = problems
                        .iter()
                        .filter(|p| p.fault == Fault::TooDeep)
                        .count();
                    assert_eq!(deep, usize::from(n < 4), "{times} {n}");
                    template.fields();
                    template.check(&Fields::new());
                    assert!(template.fill(&Record::new(), Vec::new()).is_err());
                });
            }
        }
        // As deep as may be.
        for body in [
            nest(&p("{{?a}}"), &p("x"), &p("{{/a}}"), 32),
            p(&nest("{{?a}}", "x", "{{/a}}", 32)),
        ] {
            let file = word(&body);
            narrow(move || {
                let template = Template::open(&file, &TemplateOptions::default()).unwrap();
                assert_eq!(template.problems(), []);
                let mut data = Record::new();
                data.set("a", "yes");
                template.fill(&data, Vec::new()).unwrap();
            });
        }
    }
}

#[test]
#[cfg(feature = "document")]
fn shapes_of_a_slide_in_one_another() {
    let types = r#"<Types><Default Extension="xml" ContentType="application/xml"/><Override PartName="/p.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml"/></Types>"#;
    let root = r#"<Relationships><Relationship Id="r" Type="http://x/officeDocument" Target="p.xml"/></Relationships>"#;
    let show = r#"<p:presentation xmlns:p="p" xmlns:r="r"><p:sldIdLst><p:sldId r:id="a"/></p:sldIdLst></p:presentation>"#;
    let slides = r#"<Relationships><Relationship Id="a" Type="http://x/slide" Target="s.xml"/></Relationships>"#;
    let text = "<p:sp><p:txBody><a:p><a:r><a:t>x</a:t></a:r></a:p></p:txBody></p:sp>";
    for (open, middle, close) in [
        ("<p:grpSp>", text, "</p:grpSp>"),
        (
            "<mc:AlternateContent><mc:Fallback>",
            text,
            "</mc:Fallback></mc:AlternateContent>",
        ),
    ] {
        for deep in DEEP {
            let slide = format!(
                r#"<p:sld xmlns:p="p" xmlns:a="a" xmlns:mc="mc"><p:cSld><p:spTree>{}</p:spTree></p:cSld></p:sld>"#,
                nest(open, middle, close, deep)
            );
            let file = crate::common::zip(&[
                ("[Content_Types].xml", types.as_bytes()),
                ("_rels/.rels", root.as_bytes()),
                ("p.xml", show.as_bytes()),
                ("_rels/p.xml.rels", slides.as_bytes()),
                ("s.xml", slide.as_bytes()),
            ]);
            narrow(move || every_door(file));
        }
    }
}

#[test]
fn anything_in_a_sheet_in_one_another() {
    let row = |inside: &str| format!("<row>{inside}</row>");
    let text = |t: &str| row(&format!("<c t=\"inlineStr\"><is><t>{t}</t></is></c>"));
    let two = |a: &str| {
        row(&format!(
            "<c t=\"inlineStr\"><is><t>{a}</t></is></c><c><v>1</v></c>"
        ))
    };
    for deep in DEEP {
        for rows in [
            row(&format!(
                "<c><f>{}</f><v>1</v></c>",
                nest("(", "A1", ")", deep)
            )),
            row(&format!(
                "<c><f>{}</f><v>1</v></c>",
                nest("SUM(A1,", "1", ")", deep)
            )),
            row(&format!(
                "<c><f>{}</f><v>1</v></c>",
                nest("[", "", "]", deep)
            )),
            row(&format!("<c>{}</c>", nest("<x>", "<v>1</v>", "</x>", deep))),
            nest("<x>", "", "</x>", deep),
            nest(&two("{{?a}}"), &text("{{a}}"), &two("{{/a}}"), deep),
            nest(&text("{{#a}}"), &text("x"), &text("{{/a}}"), deep),
            text(&nest("{{?a}}", "x", "{{/a}}", deep)),
        ] {
            let file = crate::common::book(&rows, "");
            narrow(move || every_door(file));
        }
    }
}

#[test]
#[cfg(feature = "formats")]
fn anything_in_other_tables_in_one_another() {
    for deep in DEEP {
        let page = |inside: &str| format!("<html><table><tr><td>{inside}</table>").into_bytes();
        let ods = |rows: &str| {
            let content = format!(
                r#"<office:document-content><office:body><office:spreadsheet><table:table table:name="S">{rows}</table:table></office:spreadsheet></office:body></office:document-content>"#
            );
            crate::common::zip(&[
                (
                    "mimetype",
                    b"application/vnd.oasis.opendocument.spreadsheet",
                ),
                ("content.xml", content.as_bytes()),
            ])
        };
        for file in [
            page(&nest("<table><tr><td>", "x", "</table>", deep)),
            page(&nest("<div>", "x", "</div>", deep)),
            ods(&nest(
                "<table:table-row-group>",
                "<table:table-row/>",
                "</table:table-row-group>",
                deep,
            )),
            ods(&nest(
                "<table:table><table:table-row><table:table-cell>",
                "<text:p>x</text:p>",
                "</table:table-cell></table:table-row></table:table>",
                deep,
            )),
            ods(&format!(
                "<table:table-row><table:table-cell>{}</table:table-cell></table:table-row>",
                nest("<text:p>", "x", "</text:p>", deep)
            )),
        ] {
            narrow(move || every_door(file));
        }
    }
}
