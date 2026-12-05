"""Writes tests/cases/*.json: every file is built here (tests/make/opc.py) with the content each case expects,
so the expectations come from what was written, not from any reader. Run from the repository root:
python -I tests/make/make.py (only the standard library is needed)."""
import json
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from opc import *  # noqa: E402,F403
import cases_write  # noqa: E402

OUT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "cases")
MATH = "http://schemas.openxmlformats.org/officeDocument/2006/math"


def write(name, operation, cases, note):
    os.makedirs(OUT, exist_ok=True)
    with open(os.path.join(OUT, name), "w", encoding="utf-8") as f:
        json.dump({"operation": operation, "note": note, "cases": cases}, f, ensure_ascii=False, indent=1)
        f.write("\n")

def read_docx():
    cases = []
    structure = docx("".join([
        wp("Annual report", "Title"),
        wp("Introduction", "Heading1"),
        wp("Scope", "Heading2"),
        wp("Detail", ppr='<w:outlineLvl w:val="2"/>'),
        wp("Body text in a heading style", "Heading1", ppr='<w:outlineLvl w:val="9"/>'),
        wp(runs='<w:r><w:t>a</w:t><w:tab/><w:t>b</w:t><w:br/><w:t>c</w:t><w:noBreakHyphen/><w:t>d</w:t></w:r>'),
        wp("First point", "ListBullet"),
        wp("Sub point", ppr='<w:numPr><w:ilvl w:val="1"/><w:numId w:val="1"/></w:numPr>'),
        wp("Not numbered", "ListBullet", ppr='<w:numPr><w:numId w:val="0"/></w:numPr>'),
        wp(runs=run("See the ") + '<w:hyperlink r:id="rLink">' + run("site") + "</w:hyperlink>"),
        wp(runs=run("Page ") + '<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> PAGE </w:instrText></w:r>'
           '<w:r><w:fldChar w:fldCharType="separate"/></w:r>' + run("3") + '<w:r><w:fldChar w:fldCharType="end"/></w:r>'),
        '<w:sdt><w:sdtPr/><w:sdtContent>' + wp("In a content control") + '</w:sdtContent></w:sdt>',
        wp(runs=f'<m:oMathPara xmlns:m="{MATH}"><m:oMath><m:r><m:t>x=1</m:t></m:r></m:oMath></m:oMathPara>'),
    ]), numbering=NUMBERING, doc_rels=[("rLink", RT + "hyperlink", "https://example.com/", True)])
    cases.append({"note": "paragraph styles, heading levels from style names, style and direct outline levels, tabs and breaks, lists, a hyperlink, a field result, a content control, an equation",
                  "input": b64(structure), "params": {}, **docx_result([
                      para("Annual report", "Title"), para("Introduction", "Heading1", 1), para("Scope", "Heading2", 2),
                      para("Detail", heading=3), para("Body text in a heading style", "Heading1"), para("a\tb\nc-d"),
                      para("First point", "ListBullet", list_level=0), para("Sub point", list_level=1),
                      para("Not numbered", "ListBullet"), para("See the site"), para("Page 3"),
                      para("In a content control"), para("x=1")])})
    tables = docx(
        '<w:tbl><w:tblPr/><w:tblGrid><w:gridCol/><w:gridCol/></w:tblGrid>'
        '<w:tr>' + tc(wp("Merged across"), '<w:gridSpan w:val="2"/>') + '</w:tr>'
        '<w:tr>' + tc(wp("B1"), '<w:vMerge w:val="restart"/>') + tc(wp("B2")) + '</w:tr>'
        '<w:tr>' + tc(wp(""), '<w:vMerge/>') + tc('<w:tbl><w:tr>' + tc(wp("inner")) + '</w:tr></w:tbl>' + wp("after inner")) + '</w:tr>'
        '</w:tbl>' + wp("After the table"))
    cases.append({"note": "a table with a horizontally merged cell, a vertical merge and a nested table", "input": b64(tables), "params": {},
                  **docx_result([table([[cell([para("Merged across")], 2)],
                                        [cell([para("B1")]), cell([para("B2")])],
                                        [cell([], merged=True), cell([table([[cell([para("inner")])]]), para("after inner")])]]),
                                 para("After the table")])})
    drawing = ('<w:r><w:drawing><wp:inline><wp:extent cx="9525" cy="9525"/><wp:docPr id="1" name="Picture 1" descr="A red dot"/>'
               '<a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic>'
               '<pic:nvPicPr><pic:cNvPr id="0" name="red.png"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="rImg1"/></pic:blipFill>'
               '<pic:spPr/></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>')
    linked = drawing.replace('r:embed="rImg1"', 'r:link="rLinked"').replace('id="1" name="Picture 1" descr="A red dot"', 'id="3" name="Linked" descr="From the web"')
    vml = '<w:r><w:pict><v:shape id="shape2"><v:imagedata r:id="rImg2" o:title="Blue square"/></v:shape></w:pict></w:r>'
    images = docx(wp(runs=run("Dots: ") + drawing + vml) + wp(runs=linked) + wp(runs=drawing.replace('id="1"', 'id="4"')),
                  media=[("red.png", RED), ("blue.png", BLUE)],
                  doc_rels=[("rImg1", RT + "image", "media/red.png"), ("rImg2", RT + "image", "media/blue.png"),
                            ("rLinked", RT + "image", "https://example.com/dot.png", True)])
    refs = [{"part": "/word/media/red.png", "name": "Picture 1", "description": "A red dot"},
            {"part": "/word/media/blue.png", "name": "shape2", "description": "Blue square"}]
    body = [para("Dots: ", images=refs), para("", images=[{"part": "", "name": "Linked", "description": "From the web"}]),
            para("", images=[refs[0]])]
    for with_data in (False, True):
        cases.append({"note": "a DrawingML picture with alternative text, a VML picture, a linked picture, the same picture twice" + (", with the image bytes" if with_data else ""),
                      "input": b64(images), "params": {"images": with_data},
                      **docx_result(body, images=[img("/word/media/red.png", RED, with_data=with_data), img("/word/media/blue.png", BLUE, with_data=with_data)])})
    sep = '<w:footnote w:type="separator" w:id="-1"><w:p><w:r><w:separator/></w:r></w:p></w:footnote><w:footnote w:type="continuationSeparator" w:id="0"><w:p><w:r><w:continuationSeparator/></w:r></w:p></w:footnote>'
    notes = docx(
        wp(runs=run("Before ") + '<w:commentRangeStart w:id="0"/>' + run("commented") + run(" words") + '<w:commentRangeEnd w:id="0"/>'
           '<w:r><w:commentReference w:id="0"/></w:r>' + run(" after")) +
        wp(runs=run("Noted") + '<w:r><w:footnoteReference w:id="1"/></w:r>' + run(" and ended") + '<w:r><w:endnoteReference w:id="1"/></w:r>'),
        comments=DECL + f'<w:comments {WORD_NS}><w:comment w:id="0" w:author="Ana" w:initials="A" w:date="2026-01-02T03:04:05Z">'
                        + wp("Check this") + wp("Second line") + '</w:comment></w:comments>',
        footnotes=DECL + f'<w:footnotes {WORD_NS}>{sep}<w:footnote w:id="1">{wp("The note")}</w:footnote></w:footnotes>',
        endnotes=DECL + f'<w:endnotes {WORD_NS}>{sep.replace("footnote", "endnote")}<w:endnote w:id="1">{wp("The endnote")}</w:endnote></w:endnotes>',
        headers=[("header1.xml", DECL + f'<w:hdr {WORD_NS}>{wp("Header text")}</w:hdr>')],
        footers=[("footer1.xml", DECL + f'<w:ftr {WORD_NS}>{wp("Footer text")}</w:ftr>')])
    cases.append({"note": "a comment with its anchor across runs, a footnote, an endnote, a header and a footer", "input": b64(notes), "params": {},
                  **docx_result([para("Before commented words after", comments=["0"]), para("Noted and ended")],
                                headers=[{"part": "/word/header1.xml", "blocks": [para("Header text")]}],
                                footers=[{"part": "/word/footer1.xml", "blocks": [para("Footer text")]}],
                                footnotes=[{"id": "1", "blocks": [para("The note")]}],
                                endnotes=[{"id": "1", "blocks": [para("The endnote")]}],
                                comments=[{"id": "0", "author": "Ana", "initials": "A", "date": "2026-01-02T03:04:05Z",
                                           "text": "Check this\nSecond line", "anchor": "commented words"}])})
    cases.append({"note": "tracked changes: insertion, deletion, move, run and paragraph formatting, a deleted paragraph mark, inserted and deleted table rows",
                  "input": b64(cases_write.REVISIONS), "params": {}, **cases_write.REVISIONS_READ})
    strict = docx(wp("Strict text"), strict=True)
    cases.append({"note": "the strict namespaces of ISO/IEC 29500-1", "input": b64(strict), "params": {}, **docx_result([para("Strict text")])})
    box = ('<w:r><mc:AlternateContent><mc:Choice Requires="wps"><w:drawing><wp:anchor><wp:docPr id="5" name="Text Box 1"/>'
           '<a:graphic><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><wps:wsp><wps:txbx>'
           f'<w:txbxContent>{wp("Boxed")}</w:txbxContent></wps:txbx></wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing>'
           f'</mc:Choice><mc:Fallback><w:pict><v:shape><v:textbox><w:txbxContent>{wp("Boxed")}</w:txbxContent></v:textbox></v:shape>'
           '</w:pict></mc:Fallback></mc:AlternateContent></w:r>')
    cases.append({"note": "a text box, written as a DrawingML shape with a VML fallback, read once", "input": b64(docx(wp(runs=run("Anchor") + box))),
                  "params": {}, **docx_result([para("Anchor"), para("Boxed")])})
    cyclic = STYLES.replace("</w:styles>", '<w:style w:type="paragraph" w:styleId="A"><w:name w:val="A"/><w:basedOn w:val="B"/></w:style>'
                                         '<w:style w:type="paragraph" w:styleId="B"><w:name w:val="B"/><w:basedOn w:val="A"/></w:style></w:styles>')
    cases.append({"note": "styles based on each other in a cycle (the denial of service of docx4j GHSA-gc95-3vw8-vg43)",
                  "input": b64(docx(wp("Loop", "A"), styles=cyclic)), "params": {}, **docx_result([para("Loop", "A")])})
    cases.append({"note": "a workbook given to readDocx", "input": b64(xlsx([("S", sheet(""), "", "worksheet")])), "params": {}, **invalid("kind")})
    for note, data, problem in bad_files():
        cases.append({"note": note, "input": b64(data), "params": {}, **invalid(problem)})
    cases.append({"note": "text that is not base64", "input": "not base64!", "params": {}, **invalid("not_package")})
    write("read-docx.json", "readDocx", cases, "Files built by tests/make/make.py; each case expects what was written into it.")


XLSX_STYLES = (DECL + f'<styleSheet xmlns="{S}"><numFmts count="2"><numFmt numFmtId="164" formatCode="yyyy\\-mm\\-dd hh:mm"/>'
               '<numFmt numFmtId="165" formatCode="&quot;Day&quot; 0.00"/></numFmts>'
               '<fonts count="2"><font><sz val="11"/><name val="Calibri"/></font><font><b/><i/><u/><strike/><sz val="14"/>'
               '<color rgb="FFFF0000"/><name val="Arial"/></font></fonts>'
               '<fills count="3"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill>'
               '<fill><patternFill patternType="solid"><fgColor theme="4" tint="0.5"/></patternFill></fill></fills>'
               '<borders count="1"><border/></borders><cellStyleXfs count="1"><xf/></cellStyleXfs>'
               '<cellXfs count="6"><xf numFmtId="0" fontId="0" fillId="0"/><xf numFmtId="14" fontId="0" fillId="0"/>'
               '<xf numFmtId="164" fontId="0" fillId="0"/><xf numFmtId="21" fontId="0" fillId="0"/>'
               '<xf numFmtId="165" fontId="1" fillId="2"><alignment horizontal="center" vertical="top" wrapText="1"/></xf>'
               '<xf numFmtId="4" fontId="0" fillId="0"/></cellXfs></styleSheet>')

STYLES_OUT = [
    {"number_format": "General", "font": {"name": "Calibri", "size": "11"}},
    {"number_format": "mm-dd-yy", "font": {"name": "Calibri", "size": "11"}},
    {"number_format": "yyyy\\-mm\\-dd hh:mm", "font": {"name": "Calibri", "size": "11"}},
    {"number_format": "h:mm:ss", "font": {"name": "Calibri", "size": "11"}},
    {"number_format": "\"Day\" 0.00", "font": {"name": "Arial", "size": "14", "bold": True, "italic": True, "underline": "single",
                                               "strike": True, "color": {"rgb": "FFFF0000"}},
     "fill": {"theme": 4, "tint": "0.5"}, "horizontal": "center", "vertical": "top", "wrap": True},
    {"number_format": "#,##0.00", "font": {"name": "Calibri", "size": "11"}},
]


def read_xlsx():
    cases = []
    strings = ["Name", "Amount", "<si><r><t>Rich </t></r><r><rPr><b/></rPr><t>text</t></r><rPh sb=\"0\" eb=\"1\"><t>ルビ</t></rPh></si>"]
    rows = (
        '<row r="1">' + c("A1", 0, "s") + c("B1", 1, "s") + c("C1", 2, "s") + '</row>'
        '<row r="2">' + c("A2", inline="<t>inline</t>", t="inlineStr") + c("B2", "0.1") + c("C2", "1.0000000000000001E-2") +
        c("D2", 1, "b") + c("E2", "#DIV/0!", "e") + '</row>'
        '<row r="3" hidden="1">' + c("A3", "3", f="1+2") + c("B3", "0.2", f=("B2*2", ' t="shared" ref="B3:B5" si="0"')) + '</row>'
        '<row r="4">' + c("B4", "0.4", f=("", ' t="shared" si="0"')) + c("C4", "hi", "str", f='"h"&amp;"i"') + '</row>'
        '<row r="5">' + c("B5", "0.8", f=("", ' t="shared" si="0"')) + c("D5", "6", f=("SUM(A3:A3)*2", ' t="array" ref="D5"')) + '</row>'
        '<row r="6">' + c("A6", "45000", s=1) + c("B6", "45000.5", s=2) + c("C6", "0.75", s=3) + c("D6", "12.5", s=4) + c("E6", s=5) +
        c("F6", "1234.5", s=5) + '</row>'
        '<row r="8">' + c("A8", "8") + '</row>')
    book = xlsx([("Data", sheet(rows, before='<dimension ref="A1:F8"/><cols><col min="5" max="6" hidden="1"/></cols>',
                               after='<mergeCells count="2"><mergeCell ref="A1:B1"/><mergeCell ref="A8:C8"/></mergeCells>'), "", "worksheet"),
                 ("Secret", sheet('<row r="1">' + c("A1", "7") + '</row>'), "hidden", "worksheet"),
                 ("Deep", sheet(""), "veryHidden", "worksheet"),
                 ("Chart", None, "", "chartsheet")],
                strings=strings, styles=XLSX_STYLES,
                names='<definedNames><definedName name="Total">Data!$B$2:$B$5</definedName>'
                      '<definedName name="Local" localSheetId="1" hidden="1">Secret!$A$1</definedName></definedNames>')
    data_rows = [
        {"row": 1, "cells": [xc("A1", "string", "Name"), xc("B1", "string", "Amount"), xc("C1", "string", "Rich text")]},
        {"row": 2, "cells": [xc("A2", "string", "inline"), xc("B2", "number", "0.1"), xc("C2", "number", "1.0000000000000001E-2"),
                             xc("D2", "boolean", "1"), xc("E2", "error", "#DIV/0!")]},
        {"row": 3, "hidden": True, "cells": [xc("A3", "number", "3", "1+2"), xc("B3", "number", "0.2", "B2*2")]},
        {"row": 4, "cells": [xc("B4", "number", "0.4", "B3*2"), xc("C4", "string", "hi", '"h"&"i"')]},
        {"row": 5, "cells": [xc("B5", "number", "0.8", "B4*2"), xc("D5", "number", "6", "SUM(A3:A3)*2")]},
        {"row": 6, "cells": [xc("A6", "number", "45000", date="2023-03-15"), xc("B6", "number", "45000.5", date="2023-03-15T12:00:00"),
                             xc("C6", "number", "0.75", date="18:00:00"), xc("D6", "number", "12.5")]},
        {"row": 8, "cells": [xc("A8", "number", "8")]},
    ]
    base = {"valid": True, "problems": [], "date1904": False}
    names = [{"name": "Total", "value": "Data!$B$2:$B$5"}, {"name": "Local", "sheet": "Secret", "hidden": True, "value": "Secret!$A$1"}]
    data_sheet = {"name": "Data", "state": "visible", "kind": "worksheet", "dimension": "A1:F8", "merged": ["A1:B1", "A8:C8"],
                  "hidden_columns": ["E:F"], "rows": data_rows, "more": False}
    others = [{"name": "Secret", "state": "hidden", "kind": "worksheet", "merged": [], "rows": [{"row": 1, "cells": [xc("A1", "number", "7")]}], "more": False},
              {"name": "Deep", "state": "very_hidden", "kind": "worksheet", "merged": [], "rows": [], "more": False},
              {"name": "Chart", "state": "visible", "kind": "chartsheet", "merged": [], "rows": [], "more": False}]
    cases.append({"note": "shared, rich and inline strings, numbers as stored, booleans, errors, formulas (shared ones shifted, array, string), hidden rows and columns, dates and times by format, merged ranges, defined names, sheet states and kinds",
                  "input": b64(book), "params": {}, **base, "sheets": [data_sheet] + others, "defined_names": names})
    styled = [dict(r, cells=[dict(x, style={"A6": 1, "B6": 2, "C6": 3, "D6": 4}.get(x["ref"], 0)) for x in r["cells"]]) for r in data_rows]
    styled[5]["cells"].append(xc("E6", "empty", style=5))
    styled[5]["cells"].append(xc("F6", "number", "1234.5", style=5))
    data_rows[5]["cells"].append(xc("F6", "number", "1234.5"))
    cases.append({"note": "the same workbook, one sheet, with styles and without formulas", "input": b64(book),
                  "params": {"sheets": ["Data"], "styles": True, "formulas": False}, **base,
                  "sheets": [dict(data_sheet, rows=[dict(r, cells=[{k: v for k, v in x.items() if k != "formula"} for x in r["cells"]]) for r in styled])],
                  "defined_names": names, "styles": STYLES_OUT})
    cases.append({"note": "a window of rows: reading stops after it and the merged ranges after the rows are still found", "input": b64(book),
                  "params": {"sheets": ["Data"], "rows": {"first": 2, "count": 2}}, **base,
                  "sheets": [dict(data_sheet, rows=data_rows[1:3], more=True)], "defined_names": names})
    cases.append({"note": "a window past the last row", "input": b64(book), "params": {"sheets": ["Secret"], "rows": {"first": 5, "count": 10}}, **base,
                  "sheets": [dict(others[0], rows=[])], "defined_names": names})
    b1904 = xlsx([("S", sheet('<row r="1">' + c("A1", "0", s=1) + '</row>'), "", "worksheet")], styles=XLSX_STYLES,
                 workbook_pr='<workbookPr date1904="1"/>')
    cases.append({"note": "the 1904 date system", "input": b64(b1904), "params": {}, "valid": True, "problems": [], "date1904": True,
                  "sheets": [{"name": "S", "state": "visible", "kind": "worksheet", "merged": [], "rows": [{"row": 1, "cells": [xc("A1", "number", "0", date="1904-01-01")]}], "more": False}],
                  "defined_names": []})
    noref = xlsx([("S", sheet('<row><c><v>1</v></c><c t="b"><v>0</v></c></row><row><c><v>2</v></c></row>'), "", "worksheet")])
    cases.append({"note": "rows and cells without references count on from the previous ones", "input": b64(noref), "params": {},
                  "valid": True, "problems": [], "date1904": False,
                  "sheets": [{"name": "S", "state": "visible", "kind": "worksheet", "merged": [], "rows": [
                      {"row": 1, "cells": [xc("A1", "number", "1"), xc("B1", "boolean", "0")]}, {"row": 2, "cells": [xc("A2", "number", "2")]}], "more": False}],
                  "defined_names": []})
    cases.append({"note": "a Word document given to readXlsx", "input": b64(docx(wp("x"))), "params": {}, **invalid("kind")})
    for note, data, problem in bad_files(xlsx([("S", sheet(""), "", "worksheet")]), "xl/workbook.xml"):
        cases.append({"note": note, "input": b64(data), "params": {}, **invalid(problem)})
    write("read-xlsx.json", "readXlsx", cases, "Files built by tests/make/make.py; each case expects what was written into it.")


def read_pptx():
    pic = ('<p:pic><p:nvPicPr><p:cNvPr id="5" name="Logo" descr="Red logo"/><p:cNvPicPr/><p:nvPr/></p:nvPicPr>'
           '<p:blipFill><a:blip r:embed="rImg"/></p:blipFill><p:spPr/></p:pic>')
    tbl = ('<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="6" name="Table 1"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr>'
           '<p:xfrm/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/table"><a:tbl><a:tblGrid/>'
           '<a:tr h="1"><a:tc><a:txBody><a:bodyPr/><a:p><a:r><a:t>Q1</a:t></a:r></a:p></a:txBody></a:tc>'
           '<a:tc><a:txBody><a:bodyPr/><a:p><a:r><a:t>10</a:t></a:r></a:p><a:p><a:r><a:t>units</a:t></a:r></a:p></a:txBody></a:tc></a:tr>'
           '</a:tbl></a:graphicData></a:graphic></p:graphicFrame>')
    group = '<p:grpSp><p:nvGrpSpPr><p:cNvPr id="7" name="Group"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>' + sp(8, "Inner", [("In a group", 0)]) + '</p:grpSp>'
    brk = ('<p:sp><p:nvSpPr><p:cNvPr id="9" name="Breaks"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/>'
           '<a:p><a:r><a:t>one</a:t></a:r><a:br/><a:r><a:t>two</a:t></a:r><a:fld id="{1}" type="slidenum"><a:t>2</a:t></a:fld></a:p></p:txBody></p:sp>')
    deck = pptx([
        {"xml": sp(2, "Title 1", [("Quarterly", 0), ("review", 0)], "title") + sp(3, "Content 2", [("Revenue", 0), ("Up 5%", 1)], "obj") + pic + tbl,
         "notes": ["Say hello", "Then the numbers"], "rels": [("rImg", RT + "image", "../media/logo.png")]},
        {"xml": group + brk, "show": False},
    ], media=[("logo.png", RED)])
    slides = [
        {"number": 1, "hidden": False, "layout": "Title and Content", "title": "Quarterly\nreview", "shapes": [
            {"name": "Title 1", "placeholder": "title", "paragraphs": [{"text": "Quarterly", "level": 0}, {"text": "review", "level": 0}]},
            {"name": "Content 2", "placeholder": "obj", "paragraphs": [{"text": "Revenue", "level": 0}, {"text": "Up 5%", "level": 1}]},
            {"name": "Logo", "image": {"part": "/ppt/media/logo.png", "name": "Logo", "description": "Red logo"}},
            {"name": "Table 1", "table": [["Q1", "10\nunits"]]}], "notes": ["Say hello", "Then the numbers"]},
        {"number": 2, "hidden": True, "layout": "Title and Content", "shapes": [
            {"name": "Inner", "paragraphs": [{"text": "In a group", "level": 0}]},
            {"name": "Breaks", "paragraphs": [{"text": "one\ntwo2", "level": 0}]}], "notes": []},
    ]
    for with_data in (False, True):
        cases = [] if not with_data else cases
        cases.append({"note": "title and content placeholders with levels, a picture, a table, a group, line breaks and a field, a hidden slide, speaker notes" + (", with the image bytes" if with_data else ""),
                      "input": b64(deck), "params": {"images": with_data}, "valid": True, "problems": [], "slides": slides,
                      "images": [img("/ppt/media/logo.png", RED, with_data=with_data)]})
    cases.append({"note": "a Word document given to readPptx", "input": b64(docx(wp("x"))), "params": {}, **invalid("kind")})
    for note, data, problem in bad_files(pptx([{"xml": ""}]), "ppt/presentation.xml"):
        cases.append({"note": note, "input": b64(data), "params": {}, **invalid(problem)})
    write("read-pptx.json", "readPptx", cases, "Files built by tests/make/make.py; each case expects what was written into it.")


def read_vsdx():
    cases = []
    master = ('<Shape ID="5" NameU="Process" Name="Process" Type="Shape"><Section N="Property">'
              '<Row N="Cost"><Cell N="Label" V="Cost"/><Cell N="Value" V="0"/></Row>'
              '<Row N="Owner"><Cell N="Label" V="Owner"/><Cell N="Value" V="nobody"/></Row></Section><Text>Process</Text></Shape>')
    page = ('<Shapes>'
            '<Shape ID="1" NameU="Process.1" Name="Step one" Master="2"><Section N="Property"><Row N="Cost"><Cell N="Value" V="120"/></Row>'
            '<Row N="Owner" Del="1"/></Section><Text>Step one</Text></Shape>'
            '<Shape ID="2" NameU="Process.2" Master="2"/>'
            '<Shape ID="3" NameU="Group" Type="Group"><Shapes><Shape ID="4" NameU="Inner" Type="Shape"><Text>Inside\n</Text></Shape></Shapes></Shape>'
            '<Shape ID="6" NameU="Dynamic connector" Type="Shape"><Text><cp IX="0"/>link<pp IX="0"/></Text></Shape>'
            '</Shapes><Connects><Connect FromSheet="6" FromCell="BeginX" ToSheet="1" ToCell="PinX"/>'
            '<Connect FromSheet="6" FromCell="EndX" ToSheet="2" ToCell="PinX"/></Connects>')
    drawing = vsdx([("Flow", False, page), ("Back", True, '<Shapes><Shape ID="1" NameU="Frame"><Text>Company</Text></Shape></Shapes>')],
                   masters=[("2", "Process", master)])
    cases.append({"note": "shapes from a master with inherited and overridden text and shape data, a deleted data row, a group, a connector and its connections, a background page",
                  "input": b64(drawing), "valid": True, "problems": [], "pages": [
                      {"name": "Flow", "background": False, "shapes": [
                          {"id": "1", "name": "Step one", "master": "Process", "text": "Step one", "data": [{"name": "Cost", "label": "Cost", "value": "120"}]},
                          {"id": "2", "name": "Process.2", "master": "Process", "text": "Process",
                           "data": [{"name": "Cost", "label": "Cost", "value": "0"}, {"name": "Owner", "label": "Owner", "value": "nobody"}]},
                          {"id": "3", "name": "Group", "text": ""},
                          {"id": "4", "parent": "3", "name": "Inner", "text": "Inside"},
                          {"id": "6", "name": "Dynamic connector", "text": "link"}],
                       "connects": [{"from": "6", "to": "1"}, {"from": "6", "to": "2"}]},
                      {"name": "Back", "background": True, "shapes": [{"id": "1", "name": "Frame", "text": "Company"}], "connects": []}]})
    cases.append({"note": "a Word document given to readVsdx", "input": b64(docx(wp("x"))), **invalid("kind")})
    for note, data, problem in bad_files(vsdx([("P", False, "")]), "visio/pages/pages.xml"):
        cases.append({"note": note, "input": b64(data), **invalid(problem)})
    write("read-vsdx.json", "readVsdx", cases, "Files built by tests/make/make.py; each case expects what was written into it.")


if __name__ == "__main__":
    read_docx()
    read_xlsx()
    read_pptx()
    read_vsdx()
    cases_write.main(write)
