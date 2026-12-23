use office::{
    Asked, Data, Fault, Field, Fields, Kind, List, Record, Sort, Template, TemplateOptions, Value,
    Words,
};

use crate::common::{data, has, part, zip};

const W: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"";

const RELATIONS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// A document of these paragraphs and tables, and a header.
fn file(body: &str, header: &str, more: &str) -> Vec<u8> {
    let types = "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.template.main+xml\"/></Types>";
    let root = format!(
        "<Relationships><Relationship Id=\"r\" Type=\"{RELATIONS}/officeDocument\" Target=\"word/document.xml\"/></Relationships>"
    );
    let relations = format!(
        "<Relationships><Relationship Id=\"h\" Type=\"{RELATIONS}/header\" Target=\"header1.xml\"/>{more}</Relationships>"
    );
    let body = format!(
        "<?xml version=\"1.0\"?><w:document {W}><w:body>{body}<w:sectPr><w:pgSz w:w=\"11906\"/><w:pgMar w:left=\"1440\" w:right=\"1440\"/></w:sectPr></w:body></w:document>"
    );
    let header = format!("<w:hdr {W}>{header}</w:hdr>");
    zip(&[
        ("[Content_Types].xml", types.as_bytes()),
        ("_rels/.rels", root.as_bytes()),
        ("word/document.xml", body.as_bytes()),
        ("word/_rels/document.xml.rels", relations.as_bytes()),
        ("word/header1.xml", header.as_bytes()),
        ("word/other.xml", b"<as it is/>"),
    ])
}

fn open(body: &str) -> Template {
    Template::open(&file(body, "<w:p/>", ""), &TemplateOptions::default()).unwrap()
}

fn sample() -> Record<'static> {
    let mut lines = List::new(["item", "price", "parts"]);
    let parts = |names: &[&'static str]| {
        let mut list = List::new(["part"]);
        for name in names {
            list.push([*name]);
        }
        list
    };
    lines.push([
        Data::from("Bolt"),
        Data::Value("€ 1".into(), Value::Int(1)),
        parts(&["a", "b"]).into(),
    ]);
    lines.push([
        Data::from("Nut & <co>"),
        Data::from("€ 2"),
        parts(&[]).into(),
    ]);
    let mut customer = Record::new();
    customer.set("city", "Köln");
    let mut all = Record::new();
    all.set("name", "Ann")
        .set("customer", customer)
        .set("lines", lines);
    all.set("none", List::new(["item"])).set("empty", "");
    all.set("text", "=1\tone\r\ntwo\u{1}");
    all.set("photo", Data::Picture(PNG.into()));
    all
}

/// 96 by 48 dots.
const PNG: &[u8] =
    b"\x89PNG\r\n\x1a\n\0\0\0\x0DIHDR\0\0\0\x60\0\0\0\x30\x08\x02\0\0\0crc.\0\0\0\0IDAT";

/// What is between the beginning of the body and its section, with runs written as `[text]`.
fn body(file: &[u8]) -> String {
    let text = part(file, "word/document.xml");
    let from = text.find("<w:body>").unwrap() + 8;
    let to = text.rfind("<w:sectPr>").unwrap();
    text[from..to]
        .replace("<w:r><w:t xml:space=\"preserve\">", "[")
        .replace("<w:r><w:t>", "[")
        .replace("</w:t></w:r>", "]")
}

fn fill(text: &str) -> String {
    let template = open(text);
    assert_eq!(template.problems(), [], "{text}");
    match template.fill(&sample(), Vec::new()) {
        Ok(file) => body(&file),
        Err(e) => e.to_string(),
    }
}

fn p(text: &str) -> String {
    format!("<w:p>{}</w:p>", r(text))
}

fn r(text: &str) -> String {
    format!("<w:r><w:t>{text}</w:t></w:r>")
}

fn row(cells: &[&str]) -> String {
    let cells: String = cells.iter().map(|c| format!("<w:tc>{c}</w:tc>")).collect();
    format!("<w:tr>{cells}</w:tr>")
}

fn table(rows: &[String]) -> String {
    format!("<w:tbl>{}</w:tbl>", rows.concat())
}

#[test]
fn a_mark_becomes_its_text() {
    for (text, is) in [
        ("Dear {{name}}!", "<w:p>[Dear ][Ann][!]</w:p>"),
        ("{{customer.city}}{{missing}}{{empty}}", "<w:p>[Köln]</w:p>"),
        (
            "a {{?name}}yes {{name}}{{/name}}{{^name}}no{{/name}}",
            "<w:p>[a ][yes ][Ann]</w:p>",
        ),
        (
            "{{#lines}}{{item}}, {{/lines}}.",
            "<w:p>[Bolt][, ][Nut &amp; &lt;co&gt;][, ][.]</w:p>",
        ),
        (
            "{{#lines}}{{lines.item}}{{#parts}}{{part}}{{/parts}}{{/lines}}",
            "<w:p>[Bolt][a][b][Nut &amp; &lt;co&gt;]</w:p>",
        ),
        ("{{#none}}x{{/none}}", "<w:p></w:p>"),
        ("no marks", "<w:p>[no marks]</w:p>"),
    ] {
        assert_eq!(fill(&p(text)), is, "{text}");
    }
    let text = fill(&p("{{text}}"));
    assert_eq!(
        text,
        "<w:p>[=1</w:t><w:tab/><w:t xml:space=\"preserve\">one</w:t><w:br/><w:t xml:space=\"preserve\">two]</w:p>"
    );
    assert_eq!(fill(&p("{{lines}}")), "bad_data: {{lines}}");
    assert_eq!(fill(&p("{{#name}}x{{/name}}")), "bad_data: {{#name}}");
    assert_eq!(fill(&p("{{image:name}}")), "bad_data: {{image:name}}");
}

/// Word tears marks apart: what is filled in looks like their first letter.
#[test]
fn a_mark_in_pieces_is_one() {
    let bold = "<w:rPr><w:b/></w:rPr>";
    let text = format!(
        "<w:p><w:pPr/><w:r>{bold}<w:t>To {{</w:t></w:r><w:proofErr/><w:r><w:t>{{na</w:t></w:r><w:hyperlink><w:r><w:t>me}}}}, </w:t><w:tab/><w:t>x{{{{name}}}}</w:t></w:r></w:hyperlink></w:p>"
    );
    assert_eq!(
        fill(&text),
        format!(
            "<w:p><w:pPr/><w:r>{bold}<w:t xml:space=\"preserve\">To </w:t></w:r><w:r>{bold}<w:t xml:space=\"preserve\">Ann</w:t></w:r><w:proofErr/><w:hyperlink><w:r><w:t xml:space=\"preserve\">, </w:t><w:tab/><w:t xml:space=\"preserve\">x</w:t></w:r><X></w:hyperlink></w:p>"
        )
        .replace("<w:r><w:t xml:space=\"preserve\">", "[")
        .replace("</w:t></w:r>", "]")
        .replace("<X>", "[Ann]")
    );
}

#[test]
fn paragraphs_and_rows_are_repeated_whole() {
    let (a, b, c) = (p("{{#lines}}"), p("{{item}}"), p("{{/lines}}"));
    let nut = "Nut &amp; &lt;co&gt;";
    // Paragraphs that only hold a mark go away.
    assert_eq!(
        fill(&format!("{a}{b}{c}")),
        format!("<w:p>[Bolt]</w:p><w:p>[{nut}]</w:p>")
    );
    assert_eq!(
        fill(&(p("- {{#lines}}{{item}}") + &p("{{price}}{{/lines}}"))),
        format!("<w:p>[- ][Bolt]</w:p><w:p>[€ 1]</w:p><w:p>[- ][{nut}]</w:p><w:p>[€ 2]</w:p>")
    );
    let cell = |s: &str| format!("<w:tc><w:p>{s}</w:p></w:tc>");
    let rows = |all: &[(&str, &str)]| -> String {
        all.iter()
            .map(|(a, b)| format!("<w:tr>{}{}</w:tr>", cell(a), cell(b)))
            .collect()
    };
    let head = row(&[&p("Item"), &p("Price")]);
    let line = row(&[&p("{{#lines}}{{item}}"), &p("{{price}}{{/lines}}")]);
    let filled = rows(&[
        ("[Item]", "[Price]"),
        ("[Bolt]", "[€ 1]"),
        (&format!("[{nut}]"), "[€ 2]"),
    ]);
    assert_eq!(
        fill(&table(&[head.clone(), line])),
        format!("<w:tbl>{filled}</w:tbl>")
    );
    // The same with rows that only hold the marks.
    let lines = [
        head,
        row(&[&a, "<w:p/>"]),
        row(&[&b, &p("{{price}}")]),
        row(&[&c, "<w:p/>"]),
    ];
    assert_eq!(fill(&table(&lines)), format!("<w:tbl>{filled}</w:tbl>"));
    let none = row(&[&p("{{#none}}"), &p("{{/none}}")]);
    assert_eq!(fill(&table(&[none])), "<w:tbl></w:tbl>");
    // Rows of a group, each with rows of its own.
    let nested = [
        row(&[&p("{{#lines}}{{item}}"), "<w:p/>"]),
        row(&[&p("{{#parts}}{{part}}"), &p("{{/parts}}{{/lines}}")]),
    ];
    assert_eq!(
        fill(&table(&nested)).replace("<w:p/>", "<w:p></w:p>"),
        format!(
            "<w:tbl>{}</w:tbl>",
            rows(&[
                ("[Bolt]", ""),
                ("[a]", ""),
                ("[b]", ""),
                (&format!("[{nut}]"), "")
            ])
        )
    );
}

#[test]
fn a_cell_keeps_a_paragraph() {
    let cell = |inside: &str| table(&[format!("<w:tr><w:tc><w:tcPr/>{inside}</w:tc></w:tr>")]);
    let text = cell(&(p("{{?empty}}") + &p("x") + &p("{{/empty}}")));
    assert_eq!(fill(&text), cell("<w:p/>"));
    let text = cell(&(p("{{?name}}") + &p("x") + &p("{{/name}}")));
    assert_eq!(fill(&text), cell("<w:p>[x]</w:p>"));
    // A page that ends in a paragraph still does, and a bookmark that began in one still begins.
    let section = "<w:p><w:pPr><w:sectPr/></w:pPr><w:r><w:t>{{?name}}</w:t></w:r></w:p>";
    let marked = "<w:p><w:bookmarkStart w:id=\"1\"/><w:r><w:t>{{/name}}</w:t></w:r></w:p><w:bookmarkEnd w:id=\"1\"/>";
    assert_eq!(
        fill(&(section.to_owned() + marked)),
        "<w:p><w:pPr><w:sectPr/></w:pPr></w:p><w:bookmarkStart w:id=\"1\"/><w:bookmarkEnd w:id=\"1\"/>"
    );
    let twice = "<w:p><w:bookmarkStart w:id=\"1\"/><w:r><w:t>{{#lines}}x</w:t></w:r><w:bookmarkEnd w:id=\"1\"/></w:p>".to_owned() + &p("{{/lines}}");
    assert_eq!(
        fill(&twice),
        "<w:p><w:bookmarkStart w:id=\"1\"/>[x]<w:bookmarkEnd w:id=\"1\"/></w:p><w:p>[x]</w:p>"
    );
}

#[test]
fn headers_and_text_boxes_are_filled() {
    let boxed = format!(
        "<w:p><w:r><mc:AlternateContent><mc:Choice><wp:docPr id=\"9\" name=\"b\"/><w:txbxContent>{0}</w:txbxContent></mc:Choice><mc:Fallback><w:txbxContent>{0}</w:txbxContent></mc:Fallback></mc:AlternateContent></w:r></w:p>",
        p("{{name}}")
    );
    let text = file(&(boxed.clone() + &boxed), &p("Page of {{name}}"), "");
    let template = Template::open(&text, &TemplateOptions::default()).unwrap();
    let name = Asked {
        name: "name".into(),
        sort: Sort::Text,
        within: vec![],
    };
    assert_eq!(template.fields(), [name]);
    assert_eq!(template.kind(), Kind::Docx);
    let out = template.fill(&sample(), Vec::new()).unwrap();
    assert!(part(&out, "word/header1.xml").contains(">Ann</w:t>"));
    let text = body(&out);
    assert_eq!(text.matches("[Ann]").count(), 4);
    assert!(
        text.contains("id=\"1\" name=\"b\"") && text.contains("id=\"2\" name=\"b\""),
        "{text}"
    );
    // Made from a template of Word, it is a document. What has no mark is as it was.
    assert!(part(&out, "[Content_Types].xml").contains("wordprocessingml.document.main+xml"));
    assert_eq!(part(&out, "word/other.xml"), "<as it is/>");
    assert_eq!(out, template.fill(&sample(), Vec::new()).unwrap());
}

#[test]
fn pictures_fit_where_they_stand() {
    let cell =
        "<w:tcPr><w:tcW w:w=\"936\" w:type=\"dxa\"/></w:tcPr>".to_owned() + &p("{{image:photo}}");
    let text = p("{{image:photo}} {{image:photo 10mm}} {{image:gone}}") + &table(&[row(&[&cell])]);
    let out = open(&text).fill(&sample(), Vec::new()).unwrap();
    let text = part(&out, "word/document.xml");
    let sizes: Vec<&str> = text
        .split("<wp:extent ")
        .skip(1)
        .map(|t| &t[..t.find('/').unwrap()])
        .collect();
    // As large as it is, an inch wide; then as asked for; then as wide as the cell is between its margins.
    assert_eq!(
        sizes,
        [
            "cx=\"914400\" cy=\"457200\"",
            "cx=\"360000\" cy=\"180000\"",
            "cx=\"457200\" cy=\"228600\""
        ]
    );
    assert_eq!(text.matches("r:embed=\"filled0-1\"").count(), 3);
    assert!(has(&out, "word/media/filled0-1.png") && !has(&out, "word/media/filled0-2.png"));
    let relations = part(&out, "word/_rels/document.xml.rels");
    assert!(
        relations.contains("Id=\"h\"")
            && relations.contains("Target=\"/word/media/filled0-1.png\"")
    );
    assert!(
        part(&out, "[Content_Types].xml")
            .contains("<Default Extension=\"png\" ContentType=\"image/png\"/>")
    );
    let mut bad = sample();
    bad.set("photo", Data::Picture(b"no picture".into()));
    let e = open(&p("{{image:photo}}"))
        .fill(&bad, Vec::new())
        .unwrap_err();
    assert_eq!(e.to_string(), "bad_data: {{image:photo}}");
}

fn problems(body: &str) -> Vec<String> {
    let template = open(body);
    let all: Vec<String> = template
        .problems()
        .iter()
        .map(ToString::to_string)
        .collect();
    if let Some(first) = all.first() {
        let e = template.fill(&sample(), Vec::new()).unwrap_err();
        assert_eq!(e.to_string(), format!("bad_template: {first}"));
    }
    all
}

#[test]
fn every_wrong_mark_is_said_with_its_place() {
    let text = p("fine")
        + &p("{{name")
        + &table(&[row(&[&p("x"), &(p("") + &p("{{a:b}}"))])])
        + &p("{{#lines}}");
    assert_eq!(
        problems(&text),
        [
            "unfinished: {{name in document, paragraph 2",
            "unfinished: {{a:b}} in document, table 1, row 1, cell 2",
            "not_closed: {{#lines}} in document, paragraph 3",
        ]
    );
    for (text, fault, mark) in [
        (p("{{/a}}"), Fault::NotOpened, "{{/a}}"),
        (p("{{#a}}{{#b}}{{/a}}"), Fault::NotClosed, "{{#b}}"),
        (
            p("{{na<w:br/>me}}").replace("<w:br/>", "</w:t><w:br/><w:t>"),
            Fault::Unfinished,
            "{{na\nme}}",
        ),
        // From the middle of a table to behind it.
        (
            table(&[row(&[&p("{{#a}}")])]) + &p("{{/a}}"),
            Fault::Crossed,
            "{{#a}}",
        ),
        // One row twice, for two lists beside each other.
        (
            table(&[row(&[&p("{{#a}}"), &p("{{/a}}{{#b}}"), &p("{{/b}}")])]),
            Fault::Crossed,
            "{{#b}}",
        ),
        (
            format!(
                "<w:p>{}<w:hyperlink>{}{}</w:hyperlink></w:p>",
                r("{{#a}}"),
                r("x{{/a}}"),
                r("y")
            ),
            Fault::Crossed,
            "{{#a}}",
        ),
        (
            "<w:p><w:ins><w:r><w:t>x</w:t></w:r></w:ins></w:p>".into(),
            Fault::Revision,
            "",
        ),
        (
            "<w:p><w:r><w:commentReference/></w:r></w:p>".into(),
            Fault::Comment,
            "",
        ),
        (
            p(&("{{#a}}".repeat(33) + "x" + &"{{/a}}".repeat(33))),
            Fault::TooDeep,
            "{{#a}}",
        ),
    ] {
        let template = open(&text);
        // A section from a table to behind it holds both, whole.
        if fault == Fault::Crossed && text.starts_with("<w:tbl>") && text.ends_with("</w:p>") {
            assert_eq!(template.problems(), []);
            continue;
        }
        let found: Vec<_> = template
            .problems()
            .iter()
            .map(|p| (p.fault, p.mark.as_str()))
            .collect();
        assert_eq!(found, [(fault, mark)], "{text}");
    }
}

#[test]
fn marks_are_compared_with_the_fields_there_are() {
    let line = Fields::new()
        .with("item", Field::Text)
        .with("price", Field::Value);
    let customer = Fields::new().with("city", Field::Text);
    let fields = Fields::new()
        .with("name", Field::Text)
        .with("customer", Field::Record(customer))
        .with("lines", Field::List(line))
        .with("photo", Field::Picture);
    let faults = |text: &str| -> Vec<&str> {
        open(&p(text))
            .check(&fields)
            .iter()
            .map(|p| p.fault.code())
            .collect()
    };
    for good in [
        "{{name}}{{customer.city}}{{image:photo}}{{?photo}}{{/photo}}",
        "{{#lines}}{{item}}{{lines.price}}{{name}}{{/lines}}",
    ] {
        assert!(faults(good).is_empty(), "{good}");
    }
    for (text, is) in [
        ("{{other}}", "unknown"),
        ("{{customer.street}}", "unknown"),
        ("{{item}}", "outside"),
        ("{{lines.item}}", "outside"),
        ("{{#lines}}{{/lines}}{{item}}", "outside"),
        ("{{photo}}", "wrong_sort"),
        ("{{customer}}", "wrong_sort"),
        ("{{#name}}{{/name}}", "wrong_sort"),
        ("{{image:name}}", "wrong_sort"),
        ("{{name.number}}", "wrong_sort"),
        ("{{#lines}}{{price.number}}{{/lines}}", "misplaced"),
    ] {
        assert_eq!(faults(text), [is], "{text}");
    }
}

/// A program looks up only what a template asks for.
#[test]
fn a_template_says_what_it_asks_for() {
    let text = p(
        "{{?paid}}{{paid}}{{/paid}}{{total}}{{total.number}}{{#lines}}{{item}}{{#parts}}{{part}}{{image:item}}{{/parts}}{{^item}}{{/item}}{{/lines}}{{item}}",
    );
    let asked: Vec<String> = open(&text)
        .fields()
        .iter()
        .map(|a| format!("{:?} {} {}", a.sort, a.name, a.within.join("/")))
        .collect();
    assert_eq!(
        asked,
        [
            "Text paid ",
            "Value total ",
            "List lines ",
            "Text item lines",
            "List parts lines",
            "Text part lines/parts",
            "Picture item lines/parts",
            "Text item ",
        ]
    );
    let mut all = Record::new();
    all.set("paid", true).set("late", false);
    let text = p("{{?paid}}a{{/paid}}{{?late}}b{{/late}}{{^late}}c{{/late}}");
    let out = open(&text).fill(&all, Vec::new()).unwrap();
    assert_eq!(body(&out), "<w:p>[a][c]</w:p>");
}

/// The first problem is the one people meet first.
#[test]
fn problems_are_in_the_order_of_the_file() {
    assert_eq!(
        problems(&(p("{{#lines}}") + &p("{{item}} {{nam"))),
        [
            "not_closed: {{#lines}} in document, paragraph 1",
            "unfinished: {{nam in document, paragraph 2"
        ]
    );
}

#[test]
fn what_brings_in_other_files_is_refused() {
    let options = TemplateOptions::default();
    let code = |file: &[u8]| Template::open(file, &options).unwrap_err().to_string();
    let link = |kind: &str| {
        format!(
            "<Relationship Id=\"x\" Type=\"{RELATIONS}/{kind}\" Target=\"http://a/b\" TargetMode=\"External\"/>"
        )
    };
    for kind in ["image", "oleObject", "aFChunk"] {
        assert_eq!(
            code(&file("", "", &link(kind))),
            "refused: word/document.xml",
            "{kind}"
        );
    }
    assert!(Template::open(&file("", "", &link("hyperlink")), &options).is_ok());
    let field = "<w:p><w:r><w:fldChar w:fldCharType=\"begin\"/></w:r><w:r><w:instrText> DDE</w:instrText></w:r><w:r><w:instrText>AUTO c:\\x</w:instrText></w:r><w:r><w:fldChar w:fldCharType=\"end\"/></w:r></w:p>";
    assert_eq!(code(&file(field, "", "")), "refused: word/document.xml");
    let page = field.replace(" DDE", " PAGE").replace("AUTO c:\\x", "");
    assert!(Template::open(&file(&page, "", ""), &options).is_ok());
    // It is taken off the template it was made from.
    let settings = "<w:settings><w:attachedTemplate r:id=\"x\"/></w:settings>";
    let mut parts = Vec::new();
    let made = file("", "", "");
    for name in [
        "[Content_Types].xml",
        "_rels/.rels",
        "word/document.xml",
        "word/header1.xml",
    ] {
        parts.push((name, part(&made, name)));
    }
    parts.push(("word/settings.xml", settings.into()));
    parts.push((
        "word/_rels/settings.xml.rels",
        format!(
            "<Relationships>{}</Relationships>",
            link("attachedTemplate")
        ),
    ));
    let parts: Vec<(&str, &[u8])> = parts.iter().map(|(n, t)| (*n, t.as_bytes())).collect();
    let out = Template::open(&zip(&parts), &options)
        .unwrap()
        .fill(&Record::new(), Vec::new())
        .unwrap();
    assert_eq!(part(&out, "word/settings.xml"), "<w:settings></w:settings>");
    assert_eq!(
        part(&out, "word/_rels/settings.xml.rels"),
        "<Relationships></Relationships>"
    );
    assert_eq!(code(&data("kinds/a.pptx")), "wrong_kind: Pptx");
    assert_eq!(code(&file("<w:p>", "", "")), "damaged: word/document.xml");
    assert_eq!(
        code(&file("</w:body><!DOCTYPE a>", "", "")),
        "damaged: word/document.xml"
    );
}

#[test]
fn a_filling_has_limits() {
    let text = p("{{#lines}}{{#lines}}{{name}}{{/lines}}{{/lines}}");
    let fill = |options: TemplateOptions| {
        let made = Template::open(&file(&text, "", ""), &options)
            .and_then(|t| t.fill(&sample(), Vec::new()));
        made.map(|_| ()).map_err(|e| e.to_string())
    };
    let usual = TemplateOptions::default();
    assert_eq!(
        fill(TemplateOptions {
            repeats: 6,
            ..usual.clone()
        }),
        Ok(())
    );
    assert_eq!(
        fill(TemplateOptions {
            repeats: 5,
            ..usual.clone()
        })
        .unwrap_err(),
        "too_large: repeats"
    );
    assert_eq!(
        fill(TemplateOptions {
            output: 500,
            ..usual.clone()
        })
        .unwrap_err(),
        "too_large: output"
    );
    assert_eq!(
        fill(TemplateOptions {
            unpacked: 1000,
            ..usual
        })
        .unwrap_err(),
        "too_large: unpacked"
    );
}

#[test]
fn marks_speak_other_languages() {
    let words = Words {
        image: "图".into(),
        number: "数".into(),
    };
    let options = TemplateOptions {
        words,
        ..TemplateOptions::default()
    };
    let text = p("{{图：照片 1cm}}{{＃行}}{{名称}}{{／行}}");
    let template = Template::open(&file(&text, "", ""), &options).unwrap();
    let mut lines = List::new(["名称"]);
    lines.push(["螺丝"]);
    let mut all = Record::new();
    all.set("照片", Data::Picture(PNG.into())).set("行", lines);
    let out = template.fill(&all, Vec::new()).unwrap();
    assert!(body(&out).contains("cx=\"360000\"") && body(&out).contains("[螺丝]"));
}

/// Written by python-docx, filled in, and once more.
#[test]
fn a_filled_file_can_be_a_template_again() {
    let template = Template::open(&data("kinds/a.docx"), &TemplateOptions::default()).unwrap();
    assert_eq!(template.problems(), []);
    assert!(template.size() > 1000);
    let out = template.fill(&sample(), Vec::new()).unwrap();
    assert_eq!(
        office::kind(std::io::Cursor::new(&out)).unwrap(),
        Kind::Docx
    );
    let first = open(&(p("{{image:photo}}") + &p("{ {image:photo}}")))
        .fill(&sample(), Vec::new())
        .unwrap();
    let again = part(&first, "word/document.xml").replace("{ {", "{{");
    let mut parts: Vec<(String, Vec<u8>)> = Vec::new();
    for name in [
        "[Content_Types].xml",
        "_rels/.rels",
        "word/_rels/document.xml.rels",
        "word/header1.xml",
    ] {
        parts.push((name.into(), part(&first, name).into()));
    }
    parts.push(("word/document.xml".into(), again.into()));
    parts.push(("word/media/filled0-1.png".into(), PNG.into()));
    let parts: Vec<(&str, &[u8])> = parts
        .iter()
        .map(|(n, b)| (n.as_str(), b.as_slice()))
        .collect();
    let second = Template::open(&zip(&parts), &TemplateOptions::default()).unwrap();
    let out = second.fill(&sample(), Vec::new()).unwrap();
    assert!(has(&out, "word/media/filled0-1.png") && has(&out, "word/media/filled1-1.png"));
}

#[test]
fn notes_are_filled_and_their_problems_said() {
    let link = |name: &str| {
        format!("<Relationship Id=\"{name}\" Type=\"{RELATIONS}/{name}\" Target=\"{name}.xml\"/>")
    };
    let made = file("<w:p/>", "<w:p/>", &(link("footnotes") + &link("endnotes")));
    let open = |text: &str| {
        let notes = |name: &str| {
            format!(
                "<w:{name}s {W}><w:{name}>{}</w:{name}></w:{name}s>",
                p(text)
            )
        };
        let mut parts: Vec<(&str, Vec<u8>)> = Vec::new();
        for name in [
            "[Content_Types].xml",
            "_rels/.rels",
            "word/document.xml",
            "word/_rels/document.xml.rels",
            "word/header1.xml",
        ] {
            parts.push((name, part(&made, name).into_bytes()));
        }
        parts.push(("word/footnotes.xml", notes("footnote").into_bytes()));
        parts.push(("word/endnotes.xml", notes("endnote").into_bytes()));
        let parts: Vec<(&str, &[u8])> = parts.iter().map(|(n, b)| (*n, b.as_slice())).collect();
        Template::open(&zip(&parts), &TemplateOptions::default()).unwrap()
    };
    let out = open("{{name}}").fill(&sample(), Vec::new()).unwrap();
    for name in ["word/footnotes.xml", "word/endnotes.xml"] {
        assert!(part(&out, name).contains(">Ann</w:t>"), "{name}");
    }
    let problems = open("{{name")
        .problems()
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>();
    assert_eq!(
        problems,
        [
            "unfinished: {{name in footnotes, paragraph 1",
            "unfinished: {{name in endnotes, paragraph 1"
        ]
    );
}

#[test]
#[cfg(feature = "document")]
fn a_section_may_ask_for_one_text() {
    let template = open(&[
        p("{{?status=paid}}Thank you.{{/status}}{{?status = open }}Please pay.{{/status=open}}{{^status=paid}} Soon.{{/status}}"),
        p("{{^gone=}}there{{/gone}}{{?gone=}}nothing{{/gone}}"),
    ]
    .concat());
    assert!(template.problems().is_empty(), "{:?}", template.problems());
    let fill = |status: Data<'static>| {
        let mut data = Record::new();
        data.set("status", status);
        template
            .fill(&data, Vec::new())
            .map(|f| {
                office::document::Document::read(&f, &Default::default())
                    .unwrap()
                    .text()
            })
            .map_err(|e| e.to_string())
    };
    assert_eq!(fill("paid".into()).unwrap(), "Thank you.\nnothing\n");
    assert_eq!(fill("open".into()).unwrap(), "Please pay. Soon.\nnothing\n");
    assert_eq!(fill(Data::None).unwrap(), " Soon.\nnothing\n");
    let list = List::new(["a"]);
    assert_eq!(fill(list.into()).unwrap_err(), "bad_data: {{?status=paid}}");
    let asked = template.fields();
    assert_eq!(
        (asked[0].name.as_str(), asked[0].sort),
        ("status", Sort::Text)
    );
    let fields = Fields::new()
        .with("status", Field::List(Fields::new()))
        .with("gone", Field::Text);
    assert_eq!(template.check(&fields)[0].fault, Fault::WrongSort);
}
