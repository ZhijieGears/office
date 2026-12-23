use office::document::{Block, Document, DocumentOptions, Marked, Role};

use crate::common::zip;

const TYPES: &str = r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#;
const ROOT: &str = r#"<Relationships><Relationship Id="r" Type="http://x/officeDocument" Target="word/document.xml"/><Relationship Id="p" Type="http://x/metadata/core-properties" Target="docProps/core.xml"/></Relationships>"#;

/// A Word file by what is in its body and the parts beside it, each `kind part content`.
fn word(body: &str, others: &[(&str, &str, &str)]) -> Vec<u8> {
    let document = format!(
        r#"<w:document xmlns:w="w" xmlns:r="r" xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:v="urn:schemas-microsoft-com:vml"><w:body>{body}</w:body></w:document>"#
    );
    let mut relations = String::from(
        r#"<Relationships><Relationship Id="web" Type="http://x/hyperlink" Target="https://example.com/a b" TargetMode="External"/>"#,
    );
    for (kind, part, _) in others {
        relations.push_str(&format!(
            r#"<Relationship Id="{kind}" Type="http://x/{kind}" Target="{part}"/>"#
        ));
    }
    relations.push_str("</Relationships>");
    let names: Vec<String> = others.iter().map(|(_, p, _)| format!("word/{p}")).collect();
    let mut parts = vec![
        ("[Content_Types].xml", TYPES.as_bytes()),
        ("_rels/.rels", ROOT.as_bytes()),
        ("word/document.xml", document.as_bytes()),
        ("word/_rels/document.xml.rels", relations.as_bytes()),
    ];
    for (name, (_, _, content)) in names.iter().zip(others) {
        parts.push((name, content.as_bytes()));
    }
    zip(&parts)
}

fn read(file: &[u8]) -> Document {
    Document::read(file, &DocumentOptions::default()).unwrap()
}

fn p(text: &str) -> String {
    format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>")
}

const STYLES: &str = r#"<w:styles xmlns:w="w"><w:style w:styleId="H1"><w:name w:val="heading 1"/><w:pPr><w:numPr><w:numId w:val="1"/></w:numPr><w:outlineLvl w:val="0"/></w:pPr></w:style>
<w:style w:styleId="H2"><w:name w:val="heading 2"/><w:pPr><w:numPr><w:ilvl w:val="1"/><w:numId w:val="1"/></w:numPr><w:outlineLvl w:val="1"/></w:pPr></w:style>
<w:style w:styleId="Mine"><w:name w:val="My heading"/><w:basedOn w:val="H2"/></w:style><w:style w:styleId="T"><w:name w:val="Title"/></w:style><w:style w:styleId="C1"><w:name w:val="toc 1"/></w:style>
<w:style w:styleId="Strong"><w:name w:val="Strong"/><w:rPr><w:b/></w:rPr></w:style></w:styles>"#;
const NUMBERING: &str = r#"<w:numbering xmlns:w="w"><w:abstractNum w:abstractNumId="7"><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/></w:lvl><w:lvl w:ilvl="1"><w:start w:val="1"/><w:numFmt w:val="lowerLetter"/><w:lvlText w:val="%1.%2)"/></w:lvl></w:abstractNum>
<w:abstractNum w:abstractNumId="8"><w:lvl w:ilvl="0"><w:numFmt w:val="bullet"/><w:lvlText w:val="&#xF0B7;"/><w:rPr><w:rFonts w:ascii="Symbol"/></w:rPr></w:lvl></w:abstractNum>
<w:abstractNum w:abstractNumId="9"><w:lvl w:ilvl="0"><w:start w:val="3"/><w:numFmt w:val="upperRoman"/><w:lvlText w:val="(%1)"/></w:lvl></w:abstractNum>
<w:num w:numId="1"><w:abstractNumId w:val="7"/></w:num><w:num w:numId="2"><w:abstractNumId w:val="8"/></w:num><w:num w:numId="3"><w:abstractNumId w:val="9"/></w:num>
<w:num w:numId="4"><w:abstractNumId w:val="9"/><w:lvlOverride w:ilvl="0"><w:startOverride w:val="1"/></w:lvlOverride></w:num></w:numbering>"#;

fn styled(style: &str, text: &str) -> String {
    format!(r#"<w:p><w:pPr><w:pStyle w:val="{style}"/></w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>"#)
}

fn item(list: u8, level: u8, text: &str) -> String {
    format!(
        r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="{level}"/><w:numId w:val="{list}"/></w:numPr></w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>"#
    )
}

#[test]
fn headings_and_lists_have_the_numbers_word_shows() {
    let body = [
        styled("T", "Contract"),
        styled("C1", "Scope 1"),
        styled("H1", "Scope"),
        styled("H2", "Goods"),
        styled("Mine", "Services"),
        styled("H1", "Price"),
        styled("Mine", "Terms"),
        item(3, 0, "three"),
        item(3, 0, "four"),
        item(4, 0, "anew"),
        item(4, 0, "two"),
        item(2, 0, "bolt"),
        item(0, 0, "no list"),
    ]
    .concat();
    let file = word(
        &body,
        &[
            ("styles", "styles.xml", STYLES),
            ("numbering", "numbering.xml", NUMBERING),
        ],
    );
    let document = read(&file);
    assert_eq!(
        document.text(),
        "Contract\n1. Scope\n1.a) Goods\n1.b) Services\n2. Price\n2.a) Terms\n(III) three\n(IV) four\n(I) anew\n(II) two\n• bolt\nno list\n"
    );
    assert_eq!(
        document.markdown(),
        "# Contract\n\n# 1. Scope\n\n## 1.a) Goods\n\n## 1.b) Services\n\n# 2. Price\n\n## 2.a) Terms\n\n- (III) three\n- (IV) four\n- (I) anew\n- (II) two\n- bolt\n\nno list\n"
    );
    let Some(Block::Paragraph(contents)) = document.blocks.get(1) else {
        panic!("{:?}", document.blocks);
    };
    assert_eq!(
        (contents.role, contents.text.as_str()),
        (Role::Contents, "Scope 1")
    );
}

#[test]
fn a_run_may_have_anything_in_it() {
    let body = r#"<w:p><w:r><w:t xml:space="preserve">a </w:t><w:tab/><w:br/><w:noBreakHyphen/><w:sym w:font="Wingdings" w:char="F0FE"/><w:softHyphen/><w:cr/></w:r>
        <w:r><w:rPr><w:rStyle w:val="Strong"/></w:rPr><w:t>bo</w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t xml:space="preserve">ld </w:t></w:r><w:r><w:rPr><w:b w:val="0"/><w:i/></w:rPr><w:t>slanted</w:t></w:r>
        <w:r><w:rPr><w:vanish/></w:rPr><w:t>secret</w:t></w:r><w:hyperlink r:id="web" w:anchor="x"><w:r><w:t>page</w:t></w:r></w:hyperlink>
        <w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> HYPERLINK "https://example.com" \l "top" </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>field</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r>
        <w:fldSimple w:instr="PAGE"><w:r><w:t>7</w:t></w:r></w:fldSimple>
        <w:r><w:fldChar w:fldCharType="begin"><w:ffData><w:checkBox><w:default w:val="0"/><w:checked/></w:checkBox></w:ffData></w:fldChar></w:r><w:r><w:instrText>FORMCHECKBOX</w:instrText></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r>
        <w:sdt><w:sdtPr><w:alias w:val="x"/></w:sdtPr><w:sdtContent><w:r><w:t> kept
 </w:t></w:r></w:sdtContent></w:sdt></w:p>"#;
    let document = read(&word(body, &[("styles", "styles.xml", STYLES)]));
    let Some(Block::Paragraph(got)) = document.blocks.first() else {
        panic!("{:?}", document.blocks);
    };
    assert_eq!(got.text, "a \t\n\u{2011}☑\nbold slantedpagefield7☒kept");
    let marks: Vec<(&str, &Marked)> = got
        .marks
        .iter()
        .map(|m| (&got.text[m.from..m.to], &m.what))
        .collect();
    assert_eq!(
        marks,
        [
            ("bold ", &Marked::Bold),
            ("slanted", &Marked::Italic),
            ("page", &Marked::Link("https://example.com/a b#x".into())),
            ("field", &Marked::Link("https://example.com#top".into())),
        ]
    );
    assert!(document.hidden);
    assert_eq!(
        document.markdown(),
        "a \t  \n\u{2011}☑  \n**bold** *slanted*[page](https://example.com/a%20b#x)[field](https://example.com#top)7☒kept\n"
    );
}

#[test]
fn cells_of_a_table_know_where_they_are() {
    let cell = |more: &str, text: &str| format!("<w:tc><w:tcPr>{more}</w:tcPr>{}</w:tc>", p(text));
    let down = r#"<w:vMerge w:val="restart"/>"#;
    let body = format!(
        r#"<w:tbl><w:tr><w:trPr><w:tblHeader/></w:trPr>{}{}</w:tr><w:tr>{}{}{}</w:tr><w:tr>{}{}{}</w:tr><w:tr><w:trPr><w:gridBefore w:val="1"/></w:trPr>{}<w:tc><w:tbl><w:tr>{}{}</w:tr></w:tbl><w:p/></w:tc></w:tr></w:tbl>"#,
        cell("", "Who"),
        cell(r#"<w:gridSpan w:val="2"/>"#, "What | how"),
        cell(down, "Ann"),
        cell("", "1"),
        cell("", "2"),
        cell("<w:vMerge/>", "unseen"),
        cell("", "3"),
        cell("", "4"),
        cell("", "5"),
        cell("", "in"),
        cell("", "side"),
    );
    let document = read(&word(&body, &[]));
    let Some(Block::Table(table)) = document.blocks.first() else {
        panic!("{:?}", document.blocks);
    };
    let places: Vec<Vec<_>> = table
        .rows
        .iter()
        .map(|r| {
            r.cells
                .iter()
                .map(|c| (c.column, c.columns, c.rows))
                .collect()
        })
        .collect();
    assert_eq!(
        places,
        [
            vec![(0, 1, 1), (1, 2, 1)],
            vec![(0, 1, 2), (1, 1, 1), (2, 1, 1)],
            vec![(1, 1, 1), (2, 1, 1)],
            vec![(1, 1, 1), (2, 1, 1)],
        ]
    );
    assert!(table.rows[0].header && !table.rows[1].header);
    assert_eq!(
        document.text(),
        "Who\tWhat | how\nAnn\t1\t2\n\t3\t4\n\t5\tin side\n"
    );
    assert_eq!(
        document.markdown(),
        "| Who | What \\| how | What \\| how |\n| --- | --- | --- |\n| Ann | 1 | 2 |\n| Ann | 3 | 4 |\n|  | 5 | \\| in \\| side \\|<br>\\| --- \\| --- \\| |\n"
    );
}

#[test]
fn tracked_changes_are_taken_or_left() {
    let by = r#"w:id="1" w:author="Ann" w:date="2026-12-01T10:00:00Z""#;
    let body = format!(
        r#"<w:p><w:r><w:t xml:space="preserve">Pay </w:t></w:r><w:del {by}><w:r><w:delText>10</w:delText></w:r><w:r><w:delText>0</w:delText></w:r></w:del><w:ins {by}><w:r><w:t>200</w:t></w:r></w:ins></w:p>
        <w:p><w:pPr><w:rPr><w:del {by}/></w:rPr></w:pPr><w:r><w:t xml:space="preserve">one, </w:t></w:r></w:p><w:p><w:r><w:t>two</w:t></w:r></w:p>
        <w:p><w:pPr><w:rPr><w:del {by}/></w:rPr></w:pPr><w:del {by}><w:r><w:delText>gone</w:delText></w:r></w:del></w:p>
        <w:p><w:pPr><w:rPr><w:ins {by}/></w:rPr></w:pPr><w:ins {by}><w:r><w:t>new</w:t></w:r></w:ins></w:p>
        <w:tbl><w:tr><w:tc>{}</w:tc></w:tr><w:tr><w:trPr><w:del {by}/></w:trPr><w:tc><w:p><w:del {by}><w:r><w:delText>row</w:delText></w:r></w:del></w:p></w:tc></w:tr></w:tbl>"#,
        p("stays")
    );
    let file = word(&body, &[]);
    let document = read(&file);
    assert_eq!(document.text(), "Pay 200\none, two\nnew\nstays\n");
    let changes: Vec<_> = document
        .changes
        .iter()
        .map(|c| (c.deleted, c.text.as_str()))
        .collect();
    assert_eq!(
        changes,
        [
            (true, "100"),
            (false, "200"),
            (true, "\n"),
            (true, "gone\n"),
            (false, "new\n"),
            (true, "row")
        ]
    );
    assert_eq!(document.changes[0].author, "Ann");
    assert_eq!(
        document.changes[0].at.unwrap().to_string(),
        "2026-12-01T10:00:00"
    );
    let before = DocumentOptions {
        original: true,
        ..DocumentOptions::default()
    };
    let before = Document::read(&file, &before).unwrap();
    assert_eq!(before.text(), "Pay 100\none, \ntwo\ngone\nstays\nrow\n");
}

#[test]
fn notes_comments_and_margins_are_beside_the_text() {
    let body = r#"<w:p><w:commentRangeStart w:id="5"/><w:r><w:t>Sum</w:t></w:r><w:r><w:endnoteReference w:id="2"/></w:r><w:commentRangeEnd w:id="5"/><w:r><w:commentReference w:id="5"/></w:r><w:r><w:t xml:space="preserve"> due</w:t></w:r><w:r><w:footnoteReference w:id="3"/></w:r></w:p>"#;
    let foot = r#"<w:footnotes xmlns:w="w"><w:footnote w:type="separator" w:id="0"><w:p/></w:footnote><w:footnote w:id="3"><w:p><w:r><w:footnoteRef/></w:r><w:r><w:t>net</w:t></w:r></w:p></w:footnote><w:footnote w:id="4"><w:p><w:r><w:t>unused</w:t></w:r></w:p></w:footnote></w:footnotes>"#;
    let end = r#"<w:endnotes xmlns:w="w"><w:endnote w:id="2"><w:p><w:r><w:t>see</w:t></w:r></w:p><w:p><w:r><w:t>annex</w:t></w:r></w:p></w:endnote></w:endnotes>"#;
    let comments = r#"<w:comments xmlns:w="w" xmlns:w14="x"><w:comment w:id="5" w:author="Bo" w:date="2026-12-02T08:00:00Z"><w:p w14:paraId="AA"><w:r><w:t>Which?</w:t></w:r></w:p></w:comment><w:comment w:id="6" w:author="Ann"><w:p w14:paraId="BB"><w:r><w:t>All</w:t></w:r></w:p></w:comment></w:comments>"#;
    let more = r#"<w15:commentsEx xmlns:w15="y"><w15:commentEx w15:paraId="AA" w15:done="1"/><w15:commentEx w15:paraId="BB" w15:paraIdParent="AA" w15:done="0"/></w15:commentsEx>"#;
    let head = format!(r#"<w:hdr xmlns:w="w">{}</w:hdr>"#, p("Example Ltd"));
    let document = read(&word(
        body,
        &[
            ("footnotes", "footnotes.xml", foot),
            ("endnotes", "endnotes.xml", end),
            ("comments", "comments.xml", comments),
            ("commentsExtended", "more.xml", more),
            ("header", "header1.xml", &head),
        ],
    ));
    assert_eq!(document.text(), "Sum[1] due[2]\n[1] see\nannex\n[2] net\n");
    assert_eq!(
        document.markdown(),
        "Sum[^1] due[^2]\n\n[^1]: see annex\n\n[^2]: net\n"
    );
    assert_eq!(document.headers, ["Example Ltd"]);
    let [first, second] = document.comments.as_slice() else {
        panic!("{:?}", document.comments);
    };
    assert_eq!(
        (first.about.as_str(), first.text.as_str(), first.done),
        ("Sum", "Which?", true)
    );
    assert_eq!((second.author.as_str(), second.answers), ("Ann", Some(0)));
}

#[test]
fn boxes_and_formulas_have_words_too() {
    let shape = |text: &str| format!("<w:txbxContent>{}</w:txbxContent>", p(text));
    let body = format!(
        r#"<w:p><w:r><w:t>before</w:t></w:r><w:r><mc:AlternateContent><mc:Choice Requires="wps"><w:drawing><wp:inline><wp:docPr id="1" name="Box"/><wps:txbx>{}</wps:txbx></wp:inline></w:drawing></mc:Choice><mc:Fallback><w:pict><v:textbox>{}</v:textbox></w:pict></mc:Fallback></mc:AlternateContent></w:r></w:p>
        <w:p><m:oMath><m:f><m:num><m:r><m:t>a+b</m:t></m:r></m:num><m:den><m:r><m:t>2</m:t></m:r></m:den></m:f><m:r><m:t>=</m:t></m:r><m:sSup><m:e><m:r><m:t>x</m:t></m:r></m:e><m:sup><m:r><m:t>2</m:t></m:r></m:sup></m:sSup><m:rad><m:deg/><m:e><m:r><m:t>n</m:t></m:r></m:e></m:rad></m:oMath></w:p>
        <w:p><w:r><w:ruby><w:rt><w:r><w:t>kan</w:t></w:r></w:rt><w:rubyBase><w:r><w:t>漢</w:t></w:r></w:rubyBase></w:ruby></w:r></w:p>"#,
        shape("in a box"),
        shape("in a box"),
    );
    assert_eq!(
        read(&word(&body, &[])).text(),
        "before\nin a box\n(a+b)/2=x^2√(n)\n漢\n"
    );
}

#[test]
fn a_document_that_is_none_is_refused() {
    let code = |file: &[u8]| {
        Document::read(file, &DocumentOptions::default())
            .unwrap_err()
            .to_string()
    };
    assert_eq!(code(&crate::common::data("kinds/a.xls")), "wrong_kind: Xls");
    assert_eq!(code(&word("<w:p>", &[])), "damaged: word/document.xml");
    assert_eq!(
        code(&word("<w:p><w:r><w:t>&x;</w:t></w:r></w:p>", &[])),
        "damaged: word/document.xml"
    );
    let deep = "<w:sdt><w:sdtContent>".repeat(300) + &"</w:sdtContent></w:sdt>".repeat(300);
    assert_eq!(code(&word(&deep, &[])), "too_large: depth");
    let small = DocumentOptions {
        unpacked: 100,
        ..DocumentOptions::default()
    };
    let e = Document::read(&word(&p("x"), &[]), &small).unwrap_err();
    assert_eq!(e.to_string(), "too_large: unpacked");
}
