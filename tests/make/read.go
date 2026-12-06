package main

import (
	"fmt"
	"strings"
)

func readDocx() []m {
	var cases []m
	structure := docx(word{Body: strings.Join([]string{
		wpStyle("Annual report", "Title"),
		wpStyle("Introduction", "Heading1"),
		wpStyle("Scope", "Heading2"),
		wpx("", `<w:outlineLvl w:val="2"/>`, run("Detail")),
		wpx("Heading1", `<w:outlineLvl w:val="9"/>`, run("Body text in a heading style")),
		wpRuns(`<w:r><w:t>a</w:t><w:tab/><w:t>b</w:t><w:br/><w:t>c</w:t><w:noBreakHyphen/><w:t>d</w:t></w:r>`),
		wpStyle("First point", "ListBullet"),
		wpx("", `<w:numPr><w:ilvl w:val="1"/><w:numId w:val="1"/></w:numPr>`, run("Sub point")),
		wpx("ListBullet", `<w:numPr><w:numId w:val="0"/></w:numPr>`, run("Not numbered")),
		wpRuns(run("See the ") + `<w:hyperlink r:id="rLink">` + run("site") + "</w:hyperlink>"),
		wpRuns(run("Page ") + `<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> PAGE </w:instrText></w:r>` +
			`<w:r><w:fldChar w:fldCharType="separate"/></w:r>` + run("3") + `<w:r><w:fldChar w:fldCharType="end"/></w:r>`),
		`<w:sdt><w:sdtPr/><w:sdtContent>` + wp("In a content control") + `</w:sdtContent></w:sdt>`,
		wpRuns(`<m:oMathPara xmlns:m="` + nsMath + `"><m:oMath><m:r><m:t>x=1</m:t></m:r></m:oMath></m:oMathPara>`),
	}, ""), Numbering: numbering, DocRels: []rel{{"rLink", rt + "hyperlink", "https://example.com/", true}}})
	cases = append(cases, with(m{
		"note":  "paragraph styles, heading levels from style names, style and direct outline levels, tabs and breaks, lists, a hyperlink, a field result, a content control, an equation",
		"input": b64(structure), "params": m{},
	}, docxResult([]m{
		paraStyle("Annual report", "Title"), with(paraStyle("Introduction", "Heading1"), m{"heading": 1}),
		with(paraStyle("Scope", "Heading2"), m{"heading": 2}), with(para("Detail"), m{"heading": 3}),
		paraStyle("Body text in a heading style", "Heading1"), para("a\tb\nc-d"),
		with(paraStyle("First point", "ListBullet"), m{"list_level": 0}), with(para("Sub point"), m{"list_level": 1}),
		paraStyle("Not numbered", "ListBullet"), para("See the site"), para("Page 3"),
		para("In a content control"), para("x=1"),
	})))

	tables := docx(word{Body: `<w:tbl><w:tblPr/><w:tblGrid><w:gridCol/><w:gridCol/></w:tblGrid>` +
		`<w:tr>` + tc(wp("Merged across"), `<w:gridSpan w:val="2"/>`) + `</w:tr>` +
		`<w:tr>` + tc(wp("B1"), `<w:vMerge w:val="restart"/>`) + tc(wp("B2"), "") + `</w:tr>` +
		`<w:tr>` + tc(wp(""), `<w:vMerge/>`) + tc(`<w:tbl><w:tr>`+tc(wp("inner"), "")+`</w:tr></w:tbl>`+wp("after inner"), "") + `</w:tr>` +
		`</w:tbl>` + wp("After the table")})
	cases = append(cases, with(m{"note": "a table with a horizontally merged cell, a vertical merge and a nested table", "input": b64(tables), "params": m{}},
		docxResult([]m{table(
			[]m{with(cell(para("Merged across")), m{"col_span": 2})},
			[]m{cell(para("B1")), cell(para("B2"))},
			[]m{with(cell(), m{"merged": true}), cell(table([]m{cell(para("inner"))}), para("after inner"))},
		), para("After the table")})))

	drawing := `<w:r><w:drawing><wp:inline><wp:extent cx="9525" cy="9525"/><wp:docPr id="1" name="Picture 1" descr="A red dot"/>` +
		`<a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic>` +
		`<pic:nvPicPr><pic:cNvPr id="0" name="red.png"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="rImg1"/></pic:blipFill>` +
		`<pic:spPr/></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>`
	linked := strings.NewReplacer(`r:embed="rImg1"`, `r:link="rLinked"`, `id="1" name="Picture 1" descr="A red dot"`, `id="3" name="Linked" descr="From the web"`).Replace(drawing)
	vml := `<w:r><w:pict><v:shape id="shape2"><v:imagedata r:id="rImg2" o:title="Blue square"/></v:shape></w:pict></w:r>`
	images := docx(word{
		Body:  wpRuns(run("Dots: ")+drawing+vml) + wpRuns(linked) + wpRuns(strings.ReplaceAll(drawing, `id="1"`, `id="4"`)),
		Media: []media{{"red.png", red}, {"blue.png", blue}},
		DocRels: []rel{
			{"rImg1", rt + "image", "media/red.png", false},
			{"rImg2", rt + "image", "media/blue.png", false},
			{"rLinked", rt + "image", "https://example.com/dot.png", true},
		},
	})
	refs := []m{
		{"part": "/word/media/red.png", "name": "Picture 1", "description": "A red dot"},
		{"part": "/word/media/blue.png", "name": "shape2", "description": "Blue square"},
	}
	body := []m{
		with(para("Dots: "), m{"images": refs}), with(para(""), m{"images": []m{{"part": "", "name": "Linked", "description": "From the web"}}}),
		with(para(""), m{"images": []m{refs[0]}}),
	}
	for _, withData := range []bool{false, true} {
		note := "a DrawingML picture with alternative text, a VML picture, a linked picture, the same picture twice"
		if withData {
			note += ", with the image bytes"
		}
		cases = append(cases, with(m{"note": note, "input": b64(images), "params": m{"images": withData}},
			docxResult(body, m{"images": []m{img("/word/media/red.png", red, withData), img("/word/media/blue.png", blue, withData)}})))
	}

	sep := `<w:footnote w:type="separator" w:id="-1"><w:p><w:r><w:separator/></w:r></w:p></w:footnote><w:footnote w:type="continuationSeparator" w:id="0"><w:p><w:r><w:continuationSeparator/></w:r></w:p></w:footnote>`
	notes := docx(word{
		Body: wpRuns(run("Before ")+`<w:commentRangeStart w:id="0"/>`+run("commented")+run(" words")+`<w:commentRangeEnd w:id="0"/>`+
			`<w:r><w:commentReference w:id="0"/></w:r>`+run(" after")) +
			wpRuns(run("Noted")+`<w:r><w:footnoteReference w:id="1"/></w:r>`+run(" and ended")+`<w:r><w:endnoteReference w:id="1"/></w:r>`),
		Comments: decl + `<w:comments ` + wordNS + `><w:comment w:id="0" w:author="Ana" w:initials="A" w:date="2026-01-02T03:04:05Z">` +
			wp("Check this") + wp("Second line") + `</w:comment></w:comments>`,
		Footnotes: decl + `<w:footnotes ` + wordNS + `>` + sep + `<w:footnote w:id="1">` + wp("The note") + `</w:footnote></w:footnotes>`,
		Endnotes:  decl + `<w:endnotes ` + wordNS + `>` + strings.ReplaceAll(sep, "footnote", "endnote") + `<w:endnote w:id="1">` + wp("The endnote") + `</w:endnote></w:endnotes>`,
		Headers:   []named{{"header1.xml", decl + `<w:hdr ` + wordNS + `>` + wp("Header text") + `</w:hdr>`}},
		Footers:   []named{{"footer1.xml", decl + `<w:ftr ` + wordNS + `>` + wp("Footer text") + `</w:ftr>`}},
	})
	cases = append(cases, with(m{"note": "a comment with its anchor across runs, a footnote, an endnote, a header and a footer", "input": b64(notes), "params": m{}},
		docxResult([]m{with(para("Before commented words after"), m{"comments": []string{"0"}}), para("Noted and ended")}, m{
			"headers":   []m{{"part": "/word/header1.xml", "blocks": []m{para("Header text")}}},
			"footers":   []m{{"part": "/word/footer1.xml", "blocks": []m{para("Footer text")}}},
			"footnotes": []m{{"id": "1", "blocks": []m{para("The note")}}},
			"endnotes":  []m{{"id": "1", "blocks": []m{para("The endnote")}}},
			"comments": []m{{
				"id": "0", "author": "Ana", "initials": "A", "date": "2026-01-02T03:04:05Z",
				"text": "Check this\nSecond line", "anchor": "commented words",
			}},
		})))
	cases = append(cases, with(m{
		"note":  "tracked changes: insertion, deletion, move, run and paragraph formatting, a deleted paragraph mark, inserted and deleted table rows",
		"input": b64(revisions()), "params": m{},
	}, revisionsRead()))
	cases = append(cases, with(m{"note": "the strict namespaces of ISO/IEC 29500-1", "input": b64(docx(word{Body: wp("Strict text"), Strict: true})), "params": m{}},
		docxResult([]m{para("Strict text")})))
	box := `<w:r><mc:AlternateContent><mc:Choice Requires="wps"><w:drawing><wp:anchor><wp:docPr id="5" name="Text Box 1"/>` +
		`<a:graphic><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><wps:wsp><wps:txbx>` +
		`<w:txbxContent>` + wp("Boxed") + `</w:txbxContent></wps:txbx></wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing>` +
		`</mc:Choice><mc:Fallback><w:pict><v:shape><v:textbox><w:txbxContent>` + wp("Boxed") + `</w:txbxContent></v:textbox></v:shape>` +
		`</w:pict></mc:Fallback></mc:AlternateContent></w:r>`
	cases = append(cases, with(m{
		"note": "a text box, written as a DrawingML shape with a VML fallback, read once", "input": b64(docx(word{Body: wpRuns(run("Anchor") + box)})),
		"params": m{},
	}, docxResult([]m{para("Anchor"), para("Boxed")})))
	cases = append(cases, with(m{
		"note":  "styles based on each other in a cycle (the denial of service of docx4j GHSA-gc95-3vw8-vg43)",
		"input": b64(docx(word{Body: wpStyle("Loop", "A"), Styles: cyclicStyles})), "params": m{},
	}, docxResult([]m{paraStyle("Loop", "A")})))
	cases = append(cases, with(m{"note": "a workbook given to readDocx", "input": b64(oneSheet()), "params": m{}}, invalid("kind")))
	cases = append(cases, badCases(plainDocx(), "word/document.xml", true)...)
	cases = append(cases, with(m{"note": "text that is not base64", "input": "not base64!", "params": m{}}, invalid("not_package")))
	return cases
}

func badCases(sample []byte, main string, params bool) []m {
	var out []m
	for _, b := range badFiles(sample, main) {
		c := with(m{"note": b.note, "input": b64(b.data)}, invalid(b.problem))
		if params {
			c["params"] = m{}
		}
		out = append(out, c)
	}
	return out
}

var xlsxStyles = decl + `<styleSheet xmlns="` + nsS + `"><numFmts count="2"><numFmt numFmtId="164" formatCode="yyyy\-mm\-dd hh:mm"/>` +
	`<numFmt numFmtId="165" formatCode="&quot;Day&quot; 0.00"/></numFmts>` +
	`<fonts count="2"><font><sz val="11"/><name val="Calibri"/></font><font><b/><i/><u/><strike/><sz val="14"/>` +
	`<color rgb="FFFF0000"/><name val="Arial"/></font></fonts>` +
	`<fills count="3"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill>` +
	`<fill><patternFill patternType="solid"><fgColor theme="4" tint="0.5"/></patternFill></fill></fills>` +
	`<borders count="1"><border/></borders><cellStyleXfs count="1"><xf/></cellStyleXfs>` +
	`<cellXfs count="6"><xf numFmtId="0" fontId="0" fillId="0"/><xf numFmtId="14" fontId="0" fillId="0"/>` +
	`<xf numFmtId="164" fontId="0" fillId="0"/><xf numFmtId="21" fontId="0" fillId="0"/>` +
	`<xf numFmtId="165" fontId="1" fillId="2"><alignment horizontal="center" vertical="top" wrapText="1"/></xf>` +
	`<xf numFmtId="4" fontId="0" fillId="0"/></cellXfs></styleSheet>`

func stylesOut() []m {
	calibri := func() m { return m{"name": "Calibri", "size": "11"} }
	return []m{
		{"number_format": "General", "font": calibri()},
		{"number_format": "mm-dd-yy", "font": calibri()},
		{"number_format": `yyyy\-mm\-dd hh:mm`, "font": calibri()},
		{"number_format": "h:mm:ss", "font": calibri()},
		{
			"number_format": `"Day" 0.00`, "font": m{
				"name": "Arial", "size": "14", "bold": true, "italic": true, "underline": "single",
				"strike": true, "color": m{"rgb": "FFFF0000"},
			},
			"fill": m{"theme": 4, "tint": "0.5"}, "horizontal": "center", "vertical": "top", "wrap": true,
		},
		{"number_format": "#,##0.00", "font": calibri()},
	}
}

type xcell struct {
	ref, value, t string
	s             int
	f, fattrs     string
	inline        string
	noValue       bool
}

func (c xcell) String() string {
	attrs := fmt.Sprintf(` r="%s"`, c.ref)
	if c.t != "" {
		attrs += fmt.Sprintf(` t="%s"`, c.t)
	}
	if c.s > 0 {
		attrs += fmt.Sprintf(` s="%d"`, c.s)
	}
	inner := ""
	if c.f != "" || c.fattrs != "" {
		inner = "<f" + c.fattrs + ">" + c.f + "</f>"
	}
	if !c.noValue {
		inner += "<v>" + c.value + "</v>"
	}
	if c.inline != "" {
		inner += "<is>" + c.inline + "</is>"
	}
	return "<c" + attrs + ">" + inner + "</c>"
}

func cv(ref, value string) string { return xcell{ref: ref, value: value}.String() }

func rowsOf(rows []m, f func(c m) m) []m {
	out := make([]m, len(rows))
	for i, r := range rows {
		nr := with(m{}, r)
		cells, _ := r["cells"].([]m)
		nc := make([]m, len(cells))
		for j, c := range cells {
			nc[j] = f(with(m{}, c))
		}
		nr["cells"] = nc
		out[i] = nr
	}
	return out
}

func readXlsx() []m {
	var cases []m
	strs := []string{"Name", "Amount", `<si><r><t>Rich </t></r><r><rPr><b/></rPr><t>text</t></r><rPh sb="0" eb="1"><t>ルビ</t></rPh></si>`}
	rows := `<row r="1">` + xcell{ref: "A1", value: "0", t: "s"}.String() + xcell{ref: "B1", value: "1", t: "s"}.String() + xcell{ref: "C1", value: "2", t: "s"}.String() + `</row>` +
		`<row r="2">` + xcell{ref: "A2", inline: "<t>inline</t>", t: "inlineStr", noValue: true}.String() + cv("B2", "0.1") + cv("C2", "1.0000000000000001E-2") +
		xcell{ref: "D2", value: "1", t: "b"}.String() + xcell{ref: "E2", value: "#DIV/0!", t: "e"}.String() + `</row>` +
		`<row r="3" hidden="1">` + xcell{ref: "A3", value: "3", f: "1+2"}.String() + xcell{ref: "B3", value: "0.2", f: "B2*2", fattrs: ` t="shared" ref="B3:B5" si="0"`}.String() + `</row>` +
		`<row r="4">` + xcell{ref: "B4", value: "0.4", fattrs: ` t="shared" si="0"`}.String() + xcell{ref: "C4", value: "hi", t: "str", f: `"h"&amp;"i"`}.String() + `</row>` +
		`<row r="5">` + xcell{ref: "B5", value: "0.8", fattrs: ` t="shared" si="0"`}.String() + xcell{ref: "D5", value: "6", f: "SUM(A3:A3)*2", fattrs: ` t="array" ref="D5"`}.String() + `</row>` +
		`<row r="6">` + xcell{ref: "A6", value: "45000", s: 1}.String() + xcell{ref: "B6", value: "45000.5", s: 2}.String() + xcell{ref: "C6", value: "0.75", s: 3}.String() +
		xcell{ref: "D6", value: "12.5", s: 4}.String() + xcell{ref: "E6", s: 5, noValue: true}.String() + xcell{ref: "F6", value: "1234.5", s: 5}.String() + `</row>` +
		`<row r="8">` + cv("A8", "8") + `</row>`
	wb := xlsx(book{
		Sheets: []xsheet{
			{"Data", sheetWith(`<dimension ref="A1:F8"/><cols><col min="5" max="6" hidden="1"/></cols>`, rows,
				`<mergeCells count="2"><mergeCell ref="A1:B1"/><mergeCell ref="A8:C8"/></mergeCells>`), "", "worksheet"},
			{"Secret", sheet(`<row r="1">` + cv("A1", "7") + `</row>`), "hidden", "worksheet"},
			{"Deep", sheet(""), "veryHidden", "worksheet"},
			{"Chart", "", "", "chartsheet"},
		}, Strings: strs, Styles: xlsxStyles,
		Names: `<definedNames><definedName name="Total">Data!$B$2:$B$5</definedName>` +
			`<definedName name="Local" localSheetId="1" hidden="1">Secret!$A$1</definedName></definedNames>`,
	})
	f := func(s string) m { return m{"formula": s} }
	date := func(s string) m { return m{"date": s} }
	dataRows := func() []m {
		return []m{
			{"row": 1, "cells": []m{xc("A1", "string", "Name"), xc("B1", "string", "Amount"), xc("C1", "string", "Rich text")}},
			{"row": 2, "cells": []m{
				xc("A2", "string", "inline"), xc("B2", "number", "0.1"), xc("C2", "number", "1.0000000000000001E-2"),
				xc("D2", "boolean", "1"), xc("E2", "error", "#DIV/0!"),
			}},
			{"row": 3, "hidden": true, "cells": []m{xc("A3", "number", "3", f("1+2")), xc("B3", "number", "0.2", f("B2*2"))}},
			{"row": 4, "cells": []m{xc("B4", "number", "0.4", f("B3*2")), xc("C4", "string", "hi", f(`"h"&"i"`))}},
			{"row": 5, "cells": []m{xc("B5", "number", "0.8", f("B4*2")), xc("D5", "number", "6", f("SUM(A3:A3)*2"))}},
			{"row": 6, "cells": []m{
				xc("A6", "number", "45000", date("2023-03-15")), xc("B6", "number", "45000.5", date("2023-03-15T12:00:00")),
				xc("C6", "number", "0.75", date("18:00:00")), xc("D6", "number", "12.5"), xc("F6", "number", "1234.5"),
			}},
			{"row": 8, "cells": []m{xc("A8", "number", "8")}},
		}
	}
	base := func() m { return m{"valid": true, "problems": []any{}, "date1904": false} }
	names := []m{{"name": "Total", "value": "Data!$B$2:$B$5"}, {"name": "Local", "sheet": "Secret", "hidden": true, "value": "Secret!$A$1"}}
	dataSheet := func(rows []m, more bool) m {
		return m{
			"name": "Data", "state": "visible", "kind": "worksheet", "dimension": "A1:F8", "merged": []string{"A1:B1", "A8:C8"},
			"hidden_columns": []string{"E:F"}, "rows": rows, "more": more,
		}
	}
	secret := func(rows []m) m {
		return m{"name": "Secret", "state": "hidden", "kind": "worksheet", "merged": []any{}, "rows": rows, "more": false}
	}
	others := []m{
		secret([]m{{"row": 1, "cells": []m{xc("A1", "number", "7")}}}),
		{"name": "Deep", "state": "very_hidden", "kind": "worksheet", "merged": []any{}, "rows": []any{}, "more": false},
		{"name": "Chart", "state": "visible", "kind": "chartsheet", "merged": []any{}, "rows": []any{}, "more": false},
	}
	cases = append(cases, with(m{
		"note":  "shared, rich and inline strings, numbers as stored, booleans, errors, formulas (shared ones shifted, array, string), hidden rows and columns, dates and times by format, merged ranges, defined names, sheet states and kinds",
		"input": b64(wb), "params": m{},
	}, base(), m{"sheets": append([]m{dataSheet(dataRows(), false)}, others...), "defined_names": names}))

	styleOf := map[string]int{"A6": 1, "B6": 2, "C6": 3, "D6": 4}
	styled := rowsOf(dataRows(), func(c m) m {
		ref, _ := c["ref"].(string)
		c["style"] = styleOf[ref]
		delete(c, "formula")
		return c
	})
	row6, _ := styled[5]["cells"].([]m)
	styled[5]["cells"] = append(row6[:4], xc("E6", "empty", "", m{"style": 5}), xc("F6", "number", "1234.5", m{"style": 5}))
	cases = append(cases, with(m{
		"note": "the same workbook, one sheet, with styles and without formulas", "input": b64(wb),
		"params": m{"sheets": []string{"Data"}, "styles": true, "formulas": false},
	}, base(),
		m{"sheets": []m{dataSheet(styled, false)}, "defined_names": names, "styles": stylesOut()}))
	window := dataRows()[1:3]
	cases = append(cases, with(m{
		"note": "a window of rows: reading stops after it and the merged ranges after the rows are still found", "input": b64(wb),
		"params": m{"sheets": []string{"Data"}, "rows": m{"first": 2, "count": 2}},
	}, base(), m{"sheets": []m{dataSheet(window, true)}, "defined_names": names}))
	cases = append(cases, with(m{"note": "a window past the last row", "input": b64(wb), "params": m{"sheets": []string{"Secret"}, "rows": m{"first": 5, "count": 10}}},
		base(), m{"sheets": []m{secret([]m{})}, "defined_names": names}))
	b1904 := xlsx(book{
		Sheets: []xsheet{{"S", sheet(`<row r="1">` + xcell{ref: "A1", value: "0", s: 1}.String() + `</row>`), "", "worksheet"}},
		Styles: xlsxStyles, WorkbookPr: `<workbookPr date1904="1"/>`,
	})
	cases = append(cases, m{
		"note": "the 1904 date system", "input": b64(b1904), "params": m{}, "valid": true, "problems": []any{}, "date1904": true,
		"sheets":        []m{{"name": "S", "state": "visible", "kind": "worksheet", "merged": []any{}, "rows": []m{{"row": 1, "cells": []m{xc("A1", "number", "0", date("1904-01-01"))}}}, "more": false}},
		"defined_names": []any{},
	})
	noref := xlsx(book{Sheets: []xsheet{{"S", sheet(`<row><c><v>1</v></c><c t="b"><v>0</v></c></row><row><c><v>2</v></c></row>`), "", "worksheet"}}})
	cases = append(cases, m{
		"note": "rows and cells without references count on from the previous ones", "input": b64(noref), "params": m{},
		"valid": true, "problems": []any{}, "date1904": false,
		"sheets": []m{{"name": "S", "state": "visible", "kind": "worksheet", "merged": []any{}, "rows": []m{
			{"row": 1, "cells": []m{xc("A1", "number", "1"), xc("B1", "boolean", "0")}}, {"row": 2, "cells": []m{xc("A2", "number", "2")}},
		}, "more": false}},
		"defined_names": []any{},
	})
	cases = append(cases, with(m{"note": "a Word document given to readXlsx", "input": b64(plainDocx()), "params": m{}}, invalid("kind")))
	return append(cases, badCases(oneSheet(), "xl/workbook.xml", true)...)
}

func readPptx() []m {
	pic := `<p:pic><p:nvPicPr><p:cNvPr id="5" name="Logo" descr="Red logo"/><p:cNvPicPr/><p:nvPr/></p:nvPicPr>` +
		`<p:blipFill><a:blip r:embed="rImg"/></p:blipFill><p:spPr/></p:pic>`
	tbl := `<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="6" name="Table 1"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr>` +
		`<p:xfrm/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/table"><a:tbl><a:tblGrid/>` +
		`<a:tr h="1"><a:tc><a:txBody><a:bodyPr/><a:p><a:r><a:t>Q1</a:t></a:r></a:p></a:txBody></a:tc>` +
		`<a:tc><a:txBody><a:bodyPr/><a:p><a:r><a:t>10</a:t></a:r></a:p><a:p><a:r><a:t>units</a:t></a:r></a:p></a:txBody></a:tc></a:tr>` +
		`</a:tbl></a:graphicData></a:graphic></p:graphicFrame>`
	group := `<p:grpSp><p:nvGrpSpPr><p:cNvPr id="7" name="Group"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>` + sp(8, "Inner", []textPara{{"In a group", 0}}, "") + `</p:grpSp>`
	brk := `<p:sp><p:nvSpPr><p:cNvPr id="9" name="Breaks"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/>` +
		`<a:p><a:r><a:t>one</a:t></a:r><a:br/><a:r><a:t>two</a:t></a:r><a:fld id="{1}" type="slidenum"><a:t>2</a:t></a:fld></a:p></p:txBody></p:sp>`
	d := pptx(deck{Slides: []slide{
		{
			XML:   sp(2, "Title 1", []textPara{{"Quarterly", 0}, {"review", 0}}, "title") + sp(3, "Content 2", []textPara{{"Revenue", 0}, {"Up 5%", 1}}, "obj") + pic + tbl,
			Notes: []string{"Say hello", "Then the numbers"}, Rels: []rel{{"rImg", rt + "image", "../media/logo.png", false}},
		},
		{XML: group + brk, Hidden: true},
	}, Media: []media{{"logo.png", red}}})
	slides := []m{
		{"number": 1, "hidden": false, "layout": "Title and Content", "title": "Quarterly\nreview", "shapes": []m{
			{"name": "Title 1", "placeholder": "title", "paragraphs": []m{{"text": "Quarterly", "level": 0}, {"text": "review", "level": 0}}},
			{"name": "Content 2", "placeholder": "obj", "paragraphs": []m{{"text": "Revenue", "level": 0}, {"text": "Up 5%", "level": 1}}},
			{"name": "Logo", "image": m{"part": "/ppt/media/logo.png", "name": "Logo", "description": "Red logo"}},
			{"name": "Table 1", "table": [][]string{{"Q1", "10\nunits"}}},
		}, "notes": []string{"Say hello", "Then the numbers"}},
		{"number": 2, "hidden": true, "layout": "Title and Content", "shapes": []m{
			{"name": "Inner", "paragraphs": []m{{"text": "In a group", "level": 0}}},
			{"name": "Breaks", "paragraphs": []m{{"text": "one\ntwo2", "level": 0}}},
		}, "notes": []any{}},
	}
	var cases []m
	for _, withData := range []bool{false, true} {
		note := "title and content placeholders with levels, a picture, a table, a group, line breaks and a field, a hidden slide, speaker notes"
		if withData {
			note += ", with the image bytes"
		}
		cases = append(cases, m{
			"note": note, "input": b64(d), "params": m{"images": withData}, "valid": true, "problems": []any{}, "slides": slides,
			"images": []m{img("/ppt/media/logo.png", red, withData)},
		})
	}
	cases = append(cases, with(m{"note": "a Word document given to readPptx", "input": b64(plainDocx()), "params": m{}}, invalid("kind")))
	return append(cases, badCases(pptx(deck{Slides: []slide{{}}}), "ppt/presentation.xml", true)...)
}

func readVsdx() []m {
	master := `<Shape ID="5" NameU="Process" Name="Process" Type="Shape"><Section N="Property">` +
		`<Row N="Cost"><Cell N="Label" V="Cost"/><Cell N="Value" V="0"/></Row>` +
		`<Row N="Owner"><Cell N="Label" V="Owner"/><Cell N="Value" V="nobody"/></Row></Section><Text>Process</Text></Shape>`
	page := `<Shapes>` +
		`<Shape ID="1" NameU="Process.1" Name="Step one" Master="2"><Section N="Property"><Row N="Cost"><Cell N="Value" V="120"/></Row>` +
		`<Row N="Owner" Del="1"/></Section><Text>Step one</Text></Shape>` +
		`<Shape ID="2" NameU="Process.2" Master="2"/>` +
		`<Shape ID="3" NameU="Group" Type="Group"><Shapes><Shape ID="4" NameU="Inner" Type="Shape"><Text>Inside` + "\n" + `</Text></Shape></Shapes></Shape>` +
		`<Shape ID="6" NameU="Dynamic connector" Type="Shape"><Text><cp IX="0"/>link<pp IX="0"/></Text></Shape>` +
		`</Shapes><Connects><Connect FromSheet="6" FromCell="BeginX" ToSheet="1" ToCell="PinX"/>` +
		`<Connect FromSheet="6" FromCell="EndX" ToSheet="2" ToCell="PinX"/></Connects>`
	drawing := vsdx([]vpage{{"Flow", false, page}, {"Back", true, `<Shapes><Shape ID="1" NameU="Frame"><Text>Company</Text></Shape></Shapes>`}},
		[]vmaster{{"2", "Process", master}})
	cases := []m{{
		"note":  "shapes from a master with inherited and overridden text and shape data, a deleted data row, a group, a connector and its connections, a background page",
		"input": b64(drawing), "valid": true, "problems": []any{}, "pages": []m{
			{
				"name": "Flow", "background": false, "shapes": []m{
					{"id": "1", "name": "Step one", "master": "Process", "text": "Step one", "data": []m{{"name": "Cost", "label": "Cost", "value": "120"}}},
					{
						"id": "2", "name": "Process.2", "master": "Process", "text": "Process",
						"data": []m{{"name": "Cost", "label": "Cost", "value": "0"}, {"name": "Owner", "label": "Owner", "value": "nobody"}},
					},
					{"id": "3", "name": "Group", "text": ""},
					{"id": "4", "parent": "3", "name": "Inner", "text": "Inside"},
					{"id": "6", "name": "Dynamic connector", "text": "link"},
				},
				"connects": []m{{"from": "6", "to": "1"}, {"from": "6", "to": "2"}},
			},
			{"name": "Back", "background": true, "shapes": []m{{"id": "1", "name": "Frame", "text": "Company"}}, "connects": []any{}},
		},
	}}
	cases = append(cases, with(m{"note": "a Word document given to readVsdx", "input": b64(plainDocx())}, invalid("kind")))
	return append(cases, badCases(vsdx([]vpage{{"P", false, ""}}, nil), "visio/pages/pages.xml", false)...)
}
