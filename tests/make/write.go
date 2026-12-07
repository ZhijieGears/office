package main

import (
	"archive/zip"
	"bytes"
	"fmt"
	"io"
	"strings"
)

func rev(kind string, id int, text string) m {
	return m{"kind": kind, "id": fmt.Sprint(id), "author": "Bo", "date": "2026-02-03T00:00:00Z", "text": text}
}

func mark(id int) string {
	return fmt.Sprintf(`w:id="%d" w:author="Bo" w:date="2026-02-03T00:00:00Z"`, id)
}

func revisions() []byte {
	return docx(word{Body: strings.Join([]string{
		wpRuns(run("Kept ") + `<w:ins ` + mark(1) + `>` + run("added") + `</w:ins><w:del ` + mark(2) + `><w:r><w:delText>removed</w:delText></w:r></w:del>`),
		wpRuns(run("Start ") + `<w:moveFrom ` + mark(3) + `><w:r><w:delText>moved</w:delText></w:r></w:moveFrom>`),
		wpRuns(`<w:moveTo ` + mark(4) + `>` + run("moved") + `</w:moveTo>`),
		wpRuns(`<w:r><w:rPr><w:b/><w:rPrChange ` + mark(5) + `><w:rPr/></w:rPrChange></w:rPr><w:t>bold now</w:t></w:r>`),
		wpx("", `<w:jc w:val="center"/><w:pPrChange `+mark(6)+`><w:pPr/></w:pPrChange>`, run("Para changed")),
		wpx("", `<w:rPr><w:del `+mark(7)+`/></w:rPr>`, run("Joined ")),
		wpStyle("together", "Heading1"),
		`<w:tbl><w:tblPr/><w:tblGrid><w:gridCol/></w:tblGrid>` +
			`<w:tr><w:trPr><w:ins ` + mark(8) + `/></w:trPr>` + tc(wp("new row"), "") + `</w:tr>` +
			`<w:tr><w:trPr><w:del ` + mark(9) + `/></w:trPr>` + tc(wpRuns(`<w:del `+mark(10)+`><w:r><w:delText>old row</w:delText></w:r></w:del>`), "") + `</w:tr>` +
			`</w:tbl>`,
	}, "")})
}

func acceptedBody() []m {
	return []m{
		para("Kept added"), para("Start "), para("moved"), para("bold now"), para("Para changed"),
		with(paraStyle("Joined together", "Heading1"), m{"heading": 1}), table([]m{cell(para("new row"))}),
	}
}

func revisionsRead() m {
	return docxResult(acceptedBody(), m{"revisions": []m{
		rev("insert", 1, "added"), rev("delete", 2, "removed"), rev("move_from", 3, "moved"), rev("move_to", 4, "moved"),
		rev("format", 5, "bold now"), rev("paragraph", 6, ""), rev("paragraph_mark", 7, ""), rev("row_insert", 8, ""), rev("row_delete", 9, "old row"),
	}})
}

func valid() m { return m{"valid": true, "problems": []any{}} }

func acceptCases() []m {
	r := revisions()
	cases := []m{with(m{
		"note": "every kind of tracked change accepted; the deleted row's own deletion goes with the row", "input": b64(r),
		"accepted": 9, "file": described(partsOf(r, nil), docxResult(acceptedBody())),
	}, valid())}
	plain := docx(word{Body: wp("Nothing tracked")})
	cases = append(cases, with(m{
		"note": "a document without tracked changes", "input": b64(plain), "accepted": 0,
		"file": described(partsOf(plain, nil), docxResult([]m{para("Nothing tracked")})),
	}, valid()))
	cases = append(cases, with(m{"note": "a workbook", "input": b64(oneSheet())}, invalid("kind")))
	return append(cases, badCases(plainDocx(), "word/document.xml", false)...)
}

const draw = `<w:r><w:drawing><wp:inline><wp:extent cx="9525" cy="9525"/><wp:docPr id="1" name="Picture 1" descr="dot"/>` +
	`<a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:nvPicPr>` +
	`<pic:cNvPr id="0" name="p"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="rImg"/></pic:blipFill><pic:spPr/>` +
	`</pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>`

const noteSep = `<w:footnote w:type="separator" w:id="-1"><w:p><w:r><w:separator/></w:r></w:p></w:footnote>` +
	`<w:footnote w:type="continuationSeparator" w:id="0"><w:p><w:r><w:continuationSeparator/></w:r></w:p></w:footnote>`

var baseHeader = []named{{"header1.xml", decl + `<w:hdr ` + wordNS + `>` + wp("Base header") + `</w:hdr>`}}

func composeCases() []m {
	imgRel := []rel{{"rImg", rt + "image", "media/image1.png", false}}
	base := docx(word{Body: wp("Base start") + wpRuns(draw), Numbering: numbering, Media: []media{{"image1.png", blue}}, DocRels: imgRel, Headers: baseHeader})
	part := docx(word{
		Body: wpStyle("Part heading", "Heading1") + wpRuns(draw) + wpStyle("Quoted", "Quote") +
			wpx("", `<w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr>`, run("Item")) +
			wpRuns(run("With note")+`<w:r><w:footnoteReference w:id="1"/></w:r>`) +
			wpRuns(`<w:bookmarkStart w:id="0" w:name="mark"/><w:commentRangeStart w:id="0"/>`+run("Commented")+
				`<w:commentRangeEnd w:id="0"/><w:r><w:commentReference w:id="0"/></w:r><w:bookmarkEnd w:id="0"/>`),
		Styles:    strings.Replace(styles, "</w:styles>", `<w:style w:type="paragraph" w:styleId="Quote"><w:name w:val="Quote"/><w:basedOn w:val="Normal"/></w:style></w:styles>`, 1),
		Numbering: numbering, Media: []media{{"image1.png", red}}, DocRels: imgRel,
		Footnotes: decl + `<w:footnotes ` + wordNS + `>` + noteSep + `<w:footnote w:id="1">` + wp("The note") + `</w:footnote></w:footnotes>`,
		Comments: decl + `<w:comments ` + wordNS + `><w:comment w:id="0" w:author="Ana" w:initials="A" w:date="2026-01-02T03:04:05Z">` +
			wp("Note this") + `</w:comment></w:comments>`,
	})
	baseImg := m{"part": "/word/media/image1.png", "name": "Picture 1", "description": "dot"}
	newImg := m{"part": "/word/media/image1_2.png", "name": "Picture 1", "description": "dot"}
	header := []m{{"part": "/word/header1.xml", "blocks": []m{para("Base header")}}}
	merged := docxResult([]m{
		para("Base start"), with(para(""), m{"images": []m{baseImg}}), para("\n"), with(paraStyle("Part heading", "Heading1"), m{"heading": 1}),
		with(para(""), m{"images": []m{newImg}}), paraStyle("Quoted", "Quote"), with(para("Item"), m{"list_level": 0}), para("With note"),
		with(para("Commented"), m{"comments": []string{"1"}}),
	}, m{
		"headers": header, "footnotes": []m{{"id": "1", "blocks": []m{para("The note")}}},
		"comments": []m{{"id": "1", "author": "Ana", "initials": "A", "date": "2026-01-02T03:04:05Z", "text": "Note this", "anchor": "Commented"}},
		"images":   []m{img("/word/media/image1.png", blue, false), img("/word/media/image1_2.png", red, false)},
	})
	req := func(base []byte, ps ...m) m { return m{"base": b64(base), "parts": ps} }
	cases := []m{with(m{
		"note":    "a part appended after a page break, with its picture (renamed beside the base's of the same name), a style the base lacks, its list, a footnote, a comment and a bookmark",
		"request": req(base, m{"file": b64(part)}),
		"file":    described(partsOf(base, nil, "/word/media/image1_2.png", "/word/footnotes.xml", "/word/comments.xml"), merged),
	}, valid())}
	plain := docx(word{Body: wp("Base")})
	cases = append(cases, with(m{
		"note":    "a part whose styles are based on each other in a cycle: both come over once",
		"request": req(plain, m{"file": b64(docx(word{Body: wpStyle("Loop", "A"), Styles: cyclicStyles}))}),
		"file":    described(partsOf(plain, nil), docxResult([]m{para("Base"), para("\n"), paraStyle("Loop", "A")})),
	}, valid()))
	letter := docx(word{Body: wp("Dear customer") + wp("{{terms}}") + wp("Regards")})
	terms := docx(word{Body: wp("Term 1") + wp("Term 2")})
	cases = append(cases, with(m{
		"note":    "parts inserted at marker paragraphs",
		"request": req(letter, m{"file": b64(terms), "marker": "{{terms}}"}),
		"file":    described(partsOf(letter, nil), docxResult([]m{para("Dear customer"), para("Term 1"), para("Term 2"), para("Regards")})),
	}, valid()))
	portrait := docx(word{Body: wp("Portrait"), Headers: baseHeader})
	landscape := docx(word{Body: wp("Landscape")})
	cases = append(cases, with(m{
		"note":    "a part appended as a new section keeping its section properties; the base's header goes on",
		"request": req(portrait, m{"file": b64(landscape), "break": "section"}, m{"file": b64(terms), "break": "none"}),
		"file": described(partsOf(portrait, nil), docxResult([]m{para("Portrait"), para(""), para("Landscape"), para("Term 1"), para("Term 2")},
			m{"headers": header})),
	}, valid()))
	cases = append(cases, m{
		"note": "a marker no paragraph has", "request": req(letter, m{"file": b64(terms), "marker": "{{missing}}"}),
		"valid": false, "problems": []m{{"file": 1, "problem": "marker"}},
	})
	cases = append(cases, m{
		"note": "a part that is a binary Word document", "request": req(letter, m{"file": b64(terms)}, m{"file": b64(cfb())}),
		"valid": false, "problems": []m{{"file": 2, "problem": "legacy"}},
	})
	cases = append(cases, m{
		"note": "a base that is a workbook", "request": req(oneSheet(), m{"file": b64(terms)}),
		"valid": false, "problems": []m{{"file": 0, "problem": "kind"}},
	})
	return cases
}

func splitCases() []m {
	book := docx(word{
		Body: wp("Preface") + wpStyle("Chapter 1", "Heading1") + wpRuns(run("text 1")+draw) + wpStyle("Section 1.1", "Heading2") +
			wpStyle("Chapter 2", "Heading1") + wpRuns(run("text 2")+`<w:r><w:footnoteReference w:id="1"/></w:r>`),
		Footnotes: decl + `<w:footnotes ` + wordNS + `>` + noteSep + `<w:footnote w:id="1">` + wp("Chapter note") + `</w:footnote></w:footnotes>`,
		Media:     []media{{"image1.png", red}}, DocRels: []rel{{"rImg", rt + "image", "media/image1.png", false}},
	})
	pic := m{"part": "/word/media/image1.png", "name": "Picture 1", "description": "dot"}
	noMedia := partsOf(book, []string{"/word/media/image1.png"})
	heading := func(text, style string, level int) m { return with(paraStyle(text, style), m{"heading": level}) }
	images := m{"images": []m{img("/word/media/image1.png", red, false)}}
	pre := described(noMedia, docxResult([]m{para("Preface")}))
	ch1 := described(partsOf(book, nil), docxResult([]m{heading("Chapter 1", "Heading1", 1), with(para("text 1"), m{"images": []m{pic}}), heading("Section 1.1", "Heading2", 2)}, images))
	ch2 := described(noMedia, docxResult([]m{heading("Chapter 2", "Heading1", 1), para("text 2")}, m{"footnotes": []m{{"id": "1", "blocks": []m{para("Chapter note")}}}}))
	cases := []m{with(m{
		"note":    "split at level 1 headings: each part keeps only the pictures and notes it uses",
		"request": m{"file": b64(book), "at": "heading"}, "files": []m{pre, ch1, ch2},
	}, valid())}
	ch1a := described(partsOf(book, nil), docxResult([]m{heading("Chapter 1", "Heading1", 1), with(para("text 1"), m{"images": []m{pic}})}, images))
	s11 := described(noMedia, docxResult([]m{heading("Section 1.1", "Heading2", 2)}))
	cases = append(cases, with(m{
		"note": "split at headings of levels 1 and 2", "request": m{"file": b64(book), "at": "heading", "level": 2},
		"files": []m{pre, ch1a, s11, ch2},
	}, valid()))
	pages := docx(word{Body: wp("One") + wpRuns(`<w:r><w:br w:type="page"/><w:t>Two</w:t></w:r>`) + wpRuns(`<w:r><w:t>Three</w:t><w:br w:type="page"/></w:r>`) + wp("Four")})
	pp := partsOf(pages, nil)
	cases = append(cases, with(m{
		"note":    "split at manual page breaks: before a paragraph that starts with one, after one that ends with one",
		"request": m{"file": b64(pages), "at": "page_break"},
		"files": []m{
			described(pp, docxResult([]m{para("One")})), described(pp, docxResult([]m{para("\nTwo"), para("Three\n")})),
			described(pp, docxResult([]m{para("Four")})),
		},
	}, valid()))
	sections := docx(word{Body: wpx("", `<w:sectPr><w:pgSz w:w="16838" w:h="11906" w:orient="landscape"/></w:sectPr>`, run("S1")) + wp("S2")})
	sp := partsOf(sections, nil)
	cases = append(cases, with(m{
		"note": "split after section breaks", "request": m{"file": b64(sections), "at": "section"},
		"files": []m{described(sp, docxResult([]m{para("S1")})), described(sp, docxResult([]m{para("S2")}))},
	}, valid()))
	cases = append(cases, with(m{
		"note": "no cut: the whole document", "request": m{"file": b64(pages), "at": "section"},
		"files": []m{described(pp, docxResult([]m{para("One"), para("\nTwo"), para("Three\n"), para("Four")}))},
	}, valid()))
	cases = append(cases, with(m{"note": "a presentation", "request": m{"file": b64(pptx(deck{Slides: []slide{{}}})), "at": "heading"}}, invalid("kind")))
	return cases
}

// stamped is the package as a zip tool on Unix writes it (MS-DOS creating system off, APPNOTE.TXT 4.4.2), with a
// member time, a member comment, an extended-timestamp extra field (APPNOTE.TXT 4.5.3, header ID 0x5455) and an
// archive comment: the ZIP header metadata removeHidden's personal kind removes.
func stamped(data []byte) []byte {
	z, err := zip.NewReader(bytes.NewReader(data), int64(len(data)))
	if err != nil {
		panic(err)
	}
	var hs []*zip.FileHeader
	var bodies [][]byte
	for i, f := range z.File {
		h := header(f.Name)
		h.CreatorVersion = 3 << 8
		if i == 1 {
			h.ModifiedDate = (2026-1980)<<9 | 3<<5 | 4 //nolint:staticcheck // see dosEpoch
			h.ModifiedTime = 5<<11 | 6<<5 | 8/2        //nolint:staticcheck // see dosEpoch
			h.Comment = "edited by Ana"
			h.Extra = []byte{0x55, 0x54, 0x05, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00}
		}
		r, err := f.Open()
		if err != nil {
			panic(err)
		}
		b, err := io.ReadAll(r)
		if err != nil {
			panic(err)
		}
		hs, bodies = append(hs, h), append(bodies, b)
	}
	return zipOf(hs, bodies, "Ana's laptop")
}

func headers(parts []string) removal { return removal{"/", "personal", len(parts) + 1} }

func sanitizeCases() []m {
	ole := `<w:r><w:object><v:shape id="ole1"><v:imagedata r:id="rPrev" o:title=""/></v:shape>` +
		`<o:OLEObject Type="Embed" ProgID="Package" ShapeID="ole1" DrawAspect="Icon" ObjectID="_1" r:id="rOle"/></w:object></w:r>`
	dde := `<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> DDEAUTO c:\\windows\\system32\\cmd.exe "/k calc" </w:instrText></w:r>` +
		`<w:r><w:fldChar w:fldCharType="separate"/></w:r>` + run("cached") + `<w:r><w:fldChar w:fldCharType="end"/></w:r>`
	button := `<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> MACROBUTTON ShowSecret Click here </w:instrText></w:r>` +
		`<w:r><w:fldChar w:fldCharType="end"/></w:r>`
	simpleButton := `<w:fldSimple w:instr=" MACROBUTTON Go Press to go "/>`
	docm := docx(word{
		Body: wp("Macro document") + wpRuns(dde) + wpRuns(run("Then ")+button) + wpRuns(simpleButton) + wpRuns(ole) +
			wpRuns(`<w:hyperlink r:id="rLink">`+run("Link")+`</w:hyperlink>`),
		MainCT:   "application/vnd.ms-word.document.macroEnabled.main+xml",
		Settings: decl + `<w:settings ` + wordNS + `><w:attachedTemplate r:id="rTpl"/></w:settings>`,
		Media:    []media{{"image1.png", red}},
		DocRels: []rel{
			{"rVba", msRT + "vbaProject", "vbaProject.bin", false},
			{"rOle", rt + "oleObject", "embeddings/oleObject1.bin", false},
			{"rPrev", rt + "image", "media/image1.png", false},
			{"rLink", rt + "hyperlink", "https://example.com/", true},
		},
		RootRels: []rel{{"rUI", "http://schemas.microsoft.com/office/2007/relationships/ui/extensibility", "customUI/customUI14.xml", false}},
		Extra: []extra{
			{"word/vbaProject.bin", vbaProject("{5A8C6E43-1B2D-4F70-9E81-3C4D5E6F7A80}",
				module{"ThisDocument", "1Normal.ThisDocument", ""},
				module{"Module1", "", "Sub AutoOpen()\n    Shell \"calc.exe\"\nEnd Sub\n"}), "application/vnd.ms-office.vbaProject"},
			{"word/_rels/vbaProject.bin.rels", rels(rel{"rD", "http://schemas.microsoft.com/office/2006/relationships/wordVbaData", "vbaData.xml", false}), ""},
			{"word/vbaData.xml", decl + `<wne:vbaSuppData xmlns:wne="http://schemas.microsoft.com/office/word/2006/wordml"/>`, "application/vnd.ms-word.vbaData+xml"},
			{"word/embeddings/oleObject1.bin", []byte("OLE"), ""},
			{"word/_rels/settings.xml.rels", rels(rel{"rTpl", rt + "attachedTemplate", "https://attacker.example/t.dotm", true}), ""},
			{"customUI/customUI14.xml", decl + `<customUI xmlns="http://schemas.microsoft.com/office/2009/07/customui" onLoad="Go"/>`, ""},
		},
	})
	cleanBody := []m{para("Macro document"), para("cached"), para("Then Click here"), para("Press to go"), para(""), para("Link")}
	gone := []string{
		"/word/vbaProject.bin", "/word/_rels/vbaProject.bin.rels", "/word/vbaData.xml", "/word/embeddings/oleObject1.bin",
		"/word/media/image1.png", "/word/_rels/settings.xml.rels", "/customUI/customUI14.xml",
	}
	cases := []m{with(m{
		"note":  "a macro-enabled Word document: VBA project and its data, ribbon customization, attached template, DDEAUTO field, MACROBUTTON fields (replaced by their text), embedded package object with its preview; the hyperlink stays",
		"input": b64(docm), "params": m{}, "extension": "docx",
		"removed": removed(removal{"/customUI/customUI14.xml", "macros", 1}, removal{"/word/document.xml", "external", 1}, removal{"/word/document.xml", "macros", 3},
			removal{"/word/embeddings/oleObject1.bin", "embedded", 1}, removal{"/word/settings.xml", "external", 1},
			removal{"/word/vbaData.xml", "macros", 1}, removal{"/word/vbaProject.bin", "macros", 1}),
		"file": described(partsOf(docm, gone), docxResult(cleanBody)),
	}, valid())}
	cases = append(cases, with(m{
		"note": "hyperlinks only: the link goes, its text and the macros stay", "input": b64(docm), "params": m{"remove": []string{"hyperlinks"}},
		"extension": "docm", "removed": removed(removal{"/word/document.xml", "hyperlinks", 1}),
		"file": described(partsOf(docm, nil), docxResult([]m{
			para("Macro document"), para("cached"), para("Then "), para(""),
			with(para(""), m{"images": []m{{"part": "/word/media/image1.png", "name": "ole1"}}}), para("Link"),
		},
			m{"images": []m{img("/word/media/image1.png", red, false)}})),
	}, valid()))
	ext := decl + `<externalLink xmlns="` + nsS + `" xmlns:r="` + nsR + `"><externalBook r:id="rP"><sheetNames><sheetName val="Other"/></sheetNames></externalBook></externalLink>`
	s1 := sheet(`<row r="1">` + xcell{ref: "A1", value: "5", f: "[1]Other!A1"}.String() + xcell{ref: "B1", value: "10", f: "A1*2"}.String() + `</row>`)
	xlsm := xlsx(book{
		Sheets: []xsheet{{"Sheet1", s1, "", "worksheet"}, {"Macro1", sheet(`<row r="1">` + cv("A1", "1") + `</row>`), "", "xlMacrosheet"}},
		MainCT: "application/vnd.ms-excel.sheet.macroEnabled.main+xml",
		Names: `<definedNames><definedName name="Auto_Open">Macro1!$A$1</definedName><definedName name="Ext">[1]Other!$A$1</definedName>` +
			`<definedName name="Keep">Sheet1!$B$1</definedName></definedNames>`,
		ExtraWB: `<externalReferences><externalReference r:id="rExt"/></externalReferences>`,
		ExtraRels: []rel{
			{"rVba", msRT + "vbaProject", "vbaProject.bin", false},
			{"rExt", rt + "externalLink", "externalLinks/externalLink1.xml", false},
			{"rConn", rt + "connections", "connections.xml", false},
		},
		Extra: []extra{
			{"xl/vbaProject.bin", vbaProject("{2F4B6D81-9A3C-4E5D-8B7F-1C2D3E4F5A60}",
				module{"ThisWorkbook", "0{00020819-0000-0000-C000-000000000046}", "Private Sub Workbook_Open()\n    Shell \"calc.exe\"\nEnd Sub\n"}), "application/vnd.ms-office.vbaProject"},
			{"xl/externalLinks/externalLink1.xml", ext, ox + "spreadsheetml.externalLink+xml"},
			{"xl/externalLinks/_rels/externalLink1.xml.rels", rels(rel{"rP", rt + "externalLinkPath", "file:///C:/other.xlsx", true}), ""},
			{"xl/connections.xml", decl + `<connections xmlns="` + nsS + `"><connection id="1" name="q" type="5" refreshOnLoad="1"/></connections>`, ox + "spreadsheetml.connections+xml"},
		},
	})
	wbRead := m{
		"valid": true, "problems": []any{}, "date1904": false, "sheets": []m{{"name": "Sheet1", "state": "visible", "kind": "worksheet", "merged": []any{}, "rows": []m{
			{"row": 1, "cells": []m{xc("A1", "number", "5"), xc("B1", "number", "10", m{"formula": "A1*2"})}},
		}, "more": false}},
		"defined_names": []m{{"name": "Keep", "value": "Sheet1!$B$1"}},
	}
	cases = append(cases, with(m{
		"note":  "a macro-enabled workbook: VBA project, Excel 4.0 macro sheet with its Auto_Open name, a link to another workbook with its formulas and names, a data connection",
		"input": b64(xlsm), "params": m{}, "extension": "xlsx",
		"removed": removed(removal{"/xl/connections.xml", "external", 1}, removal{"/xl/externalLinks/externalLink1.xml", "external", 1},
			removal{"/xl/macrosheets/sheet2.xml", "macros", 1}, removal{"/xl/vbaProject.bin", "macros", 1},
			removal{"/xl/workbook.xml", "external", 1}, removal{"/xl/workbook.xml", "macros", 2}, removal{"/xl/worksheets/sheet1.xml", "external", 1}),
		"file": described(partsOf(xlsm, []string{
			"/xl/vbaProject.bin", "/xl/macrosheets/sheet2.xml", "/xl/externalLinks/externalLink1.xml",
			"/xl/externalLinks/_rels/externalLink1.xml.rels", "/xl/connections.xml",
		}), wbRead),
	}, valid()))
	video := `<p:pic><p:nvPicPr><p:cNvPr id="4" name="Video"/><p:cNvPicPr/><p:nvPr><a:videoFile r:link="rVid"/></p:nvPr></p:nvPicPr>` +
		`<p:blipFill><a:blip r:embed="rPoster"/></p:blipFill><p:spPr/></p:pic>`
	oleframe := `<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="5" name="Object 1"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm/>` +
		`<a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/presentationml/2006/ole"><p:oleObj r:id="rOle" progId="Package">` +
		`<p:embed/></p:oleObj></a:graphicData></a:graphic></p:graphicFrame>`
	link := strings.Replace(sp(6, "Linked text", []textPara{{"Click", 0}}, ""), "<a:r><a:t>Click", `<a:r><a:rPr><a:hlinkClick r:id="rHl"/></a:rPr><a:t>Click`, 1)
	d := pptx(deck{
		Slides: []slide{{XML: video + oleframe + link, Rels: []rel{
			{"rVid", rt + "video", "https://example.com/v.mp4", true},
			{"rPoster", rt + "image", "../media/poster.png", false},
			{"rOle", rt + "oleObject", "../embeddings/oleObject1.bin", false},
			{"rHl", rt + "hyperlink", "https://example.com/", true},
		}}},
		Media: []media{{"poster.png", red}}, Extra: []extra{{"ppt/embeddings/oleObject1.bin", []byte("OLE"), ""}},
	})
	cases = append(cases, with(m{
		"note":  "a presentation with a linked video, an embedded object and a hyperlink: the video link and the object go",
		"input": b64(d), "params": m{}, "extension": "pptx",
		"removed": removed(removal{"/ppt/embeddings/oleObject1.bin", "embedded", 1}, removal{"/ppt/slides/slide1.xml", "external", 1}),
		"file": described(partsOf(d, []string{"/ppt/embeddings/oleObject1.bin"}), m{
			"valid": true, "problems": []any{}, "slides": []m{
				{"number": 1, "hidden": false, "layout": "Title and Content", "shapes": []m{
					{"name": "Video", "image": m{"part": "/ppt/media/poster.png", "name": "Video"}},
					{"name": "Linked text", "paragraphs": []m{{"text": "Click", "level": 0}}},
				}, "notes": []any{}},
			},
			"images": []m{img("/ppt/media/poster.png", red, false)},
		}),
	}, valid()))
	return append(cases, badCases(plainDocx(), "word/document.xml", true)...)
}

func hiddenCases() []m {
	core := coreXML(kv{"dc:creator", "Ana"}, kv{"cp:lastModifiedBy", "Bo"}, kv{"dc:title", "Secret plan"},
		kv{"dcterms:created", "2026-01-01T00:00:00Z"}, kv{"dcterms:modified", "2026-01-02T00:00:00Z"})
	core = strings.NewReplacer("<dcterms:created>", `<dcterms:created xsi:type="dcterms:W3CDTF">`, "<dcterms:modified>", `<dcterms:modified xsi:type="dcterms:W3CDTF">`).Replace(core)
	app := decl + `<Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/extended-properties"><Template>Normal.dotm</Template>` +
		`<TotalTime>42</TotalTime><Pages>1</Pages><Application>Microsoft Office Word</Application><AppVersion>16.0000</AppVersion><Company>ACME</Company></Properties>`
	// Legacy sensitivity label properties ([MS-OFFCRYPTO] section 2.6.3), kept unless labels are asked for.
	custom := decl + `<Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/custom-properties" ` +
		`xmlns:vt="http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes"><property fmtid="{D5CDD505-2E9C-101B-9397-08002B2CF9AE}" pid="2" name="Client"><vt:lpwstr>Big Bank</vt:lpwstr></property>` +
		`<property fmtid="{D5CDD505-2E9C-101B-9397-08002B2CF9AE}" pid="3" name="MSIP_Label_11111111-2222-3333-4444-555555555555_Enabled"><vt:lpwstr>true</vt:lpwstr></property>` +
		`<property fmtid="{D5CDD505-2E9C-101B-9397-08002B2CF9AE}" pid="4" name="MSIP_Label_11111111-2222-3333-4444-555555555555_Name"><vt:lpwstr>Confidential</vt:lpwstr></property></Properties>`
	settings := decl + `<w:settings ` + wordNS + `><w:zoom w:percent="100"/><w:docVars><w:docVar w:name="x" w:val="y"/></w:docVars><w:rsids><w:rsidRoot w:val="00A1"/></w:rsids></w:settings>`
	body := `<w:p w:rsidR="00A1" w:rsidRDefault="00A1"><w:r w:rsidRPr="00B2"><w:t>Visible</w:t></w:r>` + runPr(" secret", "<w:vanish/>") + `</w:p>` +
		wpRuns(run("Styled")+runPr(" hidden", `<w:rStyle w:val="Secret"/>`)) +
		wpRuns(run("Old ")+`<w:ins `+mark(1)+`>`+run("new")+`</w:ins><w:del `+mark(2)+`><w:r><w:delText>gone</w:delText></w:r></w:del>`) +
		wpRuns(`<w:commentRangeStart w:id="0"/>`+run("Reviewed")+`<w:commentRangeEnd w:id="0"/><w:r><w:commentReference w:id="0"/></w:r>`)
	// A session ID recorded as an element of a style (ECMA-376 Part 1, 17.7.4.14 rsid), as mat2 0.15.0 strips it.
	st := strings.Replace(styles, `<w:name w:val="Secret"/>`, `<w:name w:val="Secret"/><w:rsid w:val="00C3"/>`, 1)
	// A glossary document with its own styles (ECMA-376 Part 1, 17.12), web settings, and a sensitivity label part
	// ([MS-OI29500] 3.4.1.5), which goes only when asked for.
	glossary := decl + `<w:glossaryDocument ` + wordNS + `><w:docParts><w:docPart><w:docPartPr><w:name w:val="Signature"/></w:docPartPr>` +
		`<w:docPartBody>` + wp("Ana, Head of Legal") + `</w:docPartBody></w:docPart></w:docParts></w:glossaryDocument>`
	label := decl + `<clbl:labelList xmlns:clbl="http://schemas.microsoft.com/office/2020/mipLabelMetadata"><clbl:label id="{11111111-2222-3333-4444-555555555555}" enabled="1" method="Standard" siteId="{66666666-7777-8888-9999-000000000000}" removed="0"/></clbl:labelList>`
	doc := stamped(docx(word{
		Body: body, Styles: st, Core: ptr(core), App: ptr(app), Custom: ptr(custom), Settings: settings,
		Comments: decl + `<w:comments ` + wordNS + `><w:comment w:id="0" w:author="Ana">` + wp("Private remark") + `</w:comment></w:comments>`,
		DocRels:  []rel{{"rGloss", rt + "glossaryDocument", "glossary/document.xml", false}, {"rWeb", rt + "webSettings", "webSettings.xml", false}},
		RootRels: []rel{{"rLabel", "http://schemas.microsoft.com/office/2020/02/relationships/classificationlabels", "docMetadata/LabelInfo.xml", false}},
		Extra: []extra{
			{"word/glossary/document.xml", glossary, ox + "wordprocessingml.document.glossary+xml"},
			{"word/glossary/_rels/document.xml.rels", rels(rel{"rS", rt + "styles", "styles.xml", false}), ""},
			{"word/glossary/styles.xml", styles, ox + "wordprocessingml.styles+xml"},
			{"word/webSettings.xml", decl + `<w:webSettings ` + wordNS + `><w:optimizeForBrowser/></w:webSettings>`, ox + "wordprocessingml.webSettings+xml"},
			{"docMetadata/LabelInfo.xml", label, ""},
		},
	}))
	clean := docxResult([]m{para("Visible"), para("Styled"), para("Old new"), para("Reviewed")})
	wordParts := partsOf(doc, []string{
		"/word/comments.xml", "/word/glossary/document.xml",
		"/word/glossary/_rels/document.xml.rels", "/word/glossary/styles.xml", "/word/webSettings.xml",
	})
	cases := []m{with(m{
		"note": "a Word document with document properties, custom properties, document variables, session IDs, tracked changes, a comment, hidden text, " +
			"a glossary document, web settings, sensitivity labels (a LabelInfo part and legacy custom properties) and ZIP headers with a time, " +
			"comments and an extra field: the labels stay",
		"input": b64(doc), "params": m{}, "extension": "docx",
		"removed": removed(removal{"/docProps/app.xml", "metadata", 5}, removal{"/docProps/core.xml", "metadata", 3}, removal{"/docProps/custom.xml", "metadata", 1},
			removal{"/word/comments.xml", "comments", 1}, removal{"/word/document.xml", "comments", 1}, removal{"/word/document.xml", "hidden", 2},
			removal{"/word/document.xml", "personal", 3}, removal{"/word/document.xml", "revisions", 2},
			removal{"/word/settings.xml", "metadata", 1}, removal{"/word/settings.xml", "personal", 2},
			removal{"/word/styles.xml", "personal", 1}, removal{"/word/glossary/document.xml", "hidden", 1},
			removal{"/word/webSettings.xml", "personal", 1}, headers(wordParts)),
		"file": described(wordParts, clean),
	}, valid())}
	unread := func() m {
		return docxResult([]m{para("Visible secret"), para("Styled hidden"), para("Old new"), with(para("Reviewed"), m{"comments": []string{"0"}})},
			m{
				"comments":  []m{{"id": "0", "author": "Ana", "text": "Private remark", "anchor": "Reviewed"}},
				"revisions": []m{rev("insert", 1, "new"), rev("delete", 2, "gone")},
			})
	}
	meta := []removal{
		{"/docProps/app.xml", "metadata", 5},
		{"/docProps/core.xml", "metadata", 3},
		{"/docProps/custom.xml", "metadata", 1},
		{"/word/settings.xml", "metadata", 1},
	}
	labels := []removal{{"/docMetadata/LabelInfo.xml", "labels", 1}, {"/docProps/custom.xml", "labels", 2}}
	cases = append(cases, with(m{
		"note": "metadata only: the ZIP headers, glossary, web settings and labels stay", "input": b64(doc), "params": m{"remove": []string{"metadata"}},
		"extension": "docx", "removed": removed(meta...), "file": described(partsOf(doc, nil), unread()),
	}, valid()))
	cases = append(cases, with(m{
		"note":  "the sensitivity labels, asked for: the LabelInfo part and the label properties go, the other custom property stays",
		"input": b64(doc), "params": m{"remove": []string{"labels"}}, "extension": "docx", "removed": removed(labels...),
		"file": described(partsOf(doc, []string{"/docMetadata/LabelInfo.xml"}), unread()),
	}, valid()))
	cases = append(cases, with(m{
		"note":  "metadata and labels: no custom property is left, so the part goes",
		"input": b64(doc), "params": m{"remove": []string{"metadata", "labels"}}, "extension": "docx",
		"removed": removed(append(append([]removal{}, meta...), labels...)...),
		"file":    described(partsOf(doc, []string{"/docMetadata/LabelInfo.xml", "/docProps/custom.xml"}), unread()),
	}, valid()))

	mainSheet := sheetWith(`<cols><col min="3" max="3" hidden="1"/></cols>`,
		`<row r="1">`+xcell{ref: "A1", value: "9", f: "Lookup!A1"}.String()+cv("B1", "1")+cv("C1", "2")+`</row><row r="2" hidden="1">`+cv("A2", "3")+`</row>`,
		`<pageSetup r:id="rPrint"/><legacyDrawing r:id="rVml"/>`)
	comments := decl + `<comments xmlns="` + nsS + `"><authors><author>Ana</author></authors><commentList><comment ref="B1" authorId="0"><text><t>why?</t></text></comment></commentList></comments>`
	wb := stamped(xlsx(book{
		Sheets: []xsheet{{"Main", mainSheet, "", "worksheet"}, {"Lookup", sheet(`<row r="1">` + cv("A1", "9") + `</row>`), "hidden", "worksheet"}},
		SheetRels: map[int][]rel{1: {
			{"rCom", rt + "comments", "../comments1.xml", false},
			{"rVml", rt + "vmlDrawing", "../drawings/vmlDrawing1.vml", false},
			{"rPrint", rt + "printerSettings", "../printerSettings/printerSettings1.bin", false},
		}},
		Extra: []extra{
			{"xl/comments1.xml", comments, ox + "spreadsheetml.comments+xml"},
			{"xl/printerSettings/printerSettings1.bin", append([]byte(`\\PRN-ANA\Floor 3`), make([]byte, 32)...), ox + "spreadsheetml.printerSettings"},
			{"xl/drawings/vmlDrawing1.vml", `<xml xmlns:v="urn:schemas-microsoft-com:vml"/>`, "application/vnd.openxmlformats-officedocument.vmlDrawing"},
		},
	}))
	bookParts := partsOf(wb, []string{
		"/xl/comments1.xml", "/xl/drawings/vmlDrawing1.vml", "/xl/worksheets/sheet2.xml", "/xl/worksheets/_rels/sheet1.xml.rels",
		"/xl/printerSettings/printerSettings1.bin",
	})
	cases = append(cases, with(m{
		"note":  "a workbook with a hidden sheet a formula points into, a hidden row, a hidden column, a note and printer settings",
		"input": b64(wb), "params": m{}, "extension": "xlsx",
		"removed": removed(removal{"/xl/comments1.xml", "comments", 1}, removal{"/xl/drawings/vmlDrawing1.vml", "comments", 1}, removal{"/xl/workbook.xml", "hidden", 1},
			removal{"/xl/worksheets/sheet1.xml", "hidden", 3}, removal{"/xl/worksheets/sheet2.xml", "hidden", 1},
			removal{"/xl/printerSettings/printerSettings1.bin", "personal", 1}, headers(bookParts)),
		"file": described(bookParts, m{"valid": true, "problems": []any{}, "date1904": false, "sheets": []m{{
			"name": "Main", "state": "visible", "kind": "worksheet", "merged": []any{},
			"hidden_columns": []string{"C:C"}, "rows": []m{
				{"row": 1, "cells": []m{xc("A1", "number", "9"), xc("B1", "number", "1")}},
				{"row": 2, "hidden": true, "cells": []any{}},
			}, "more": false,
		}}, "defined_names": []any{}}),
	}, valid()))

	// Tags on the presentation, view and presentation properties, a section list that names both slides ([MS-PPTX]
	// p14:sectionLst) and a slide creation ID ([MS-PPTX] p14:creationId).
	p14 := `xmlns:p14="http://schemas.microsoft.com/office/powerpoint/2010/main"`
	creation := `<p:extLst><p:ext uri="{BB962C8B-B14F-4D97-AF65-F5344CB8AC3E}"><p14:creationId ` + p14 + ` val="1234567"/></p:ext></p:extLst>`
	sections := `<p:custDataLst><p:tags r:id="rTags"/></p:custDataLst><p:extLst><p:ext uri="{521415D9-36F7-43E2-AB2F-B90AF26B5E84}">` +
		`<p14:sectionLst ` + p14 + `><p14:section name="All" id="{AAAAAAAA-0000-0000-0000-000000000001}"><p14:sldIdLst>` +
		`<p14:sldId id="256"/><p14:sldId id="257"/></p14:sldIdLst></p14:section></p14:sectionLst></p:ext></p:extLst>`
	d := stamped(pptx(deck{
		Slides: []slide{
			{
				XML: sp(2, "Title 1", []textPara{{"Public", 0}}, "title"), Notes: []string{"Speaker only"},
				Rels: []rel{{"rCm", rt + "comments", "../comments/comment1.xml", false}}, Tail: creation,
			},
			{XML: sp(2, "Title 1", []textPara{{"Hidden", 0}}, "title"), Hidden: true, Tail: strings.Replace(creation, "1234567", "7654321", 1)},
		},
		PresRels: []rel{
			{"rAuth", rt + "commentAuthors", "commentAuthors.xml", false},
			{"rTags", rt + "tags", "tags/tag1.xml", false},
			{"rView", rt + "viewProps", "viewProps.xml", false},
			{"rProps", rt + "presProps", "presProps.xml", false},
		},
		PresExtra: sections,
		Extra: []extra{
			{"ppt/tags/tag1.xml", decl + `<p:tagLst ` + presNS + `><p:tag name="CRM_CASE" val="ACME-4711"/></p:tagLst>`, ox + "presentationml.tags+xml"},
			{"ppt/viewProps.xml", decl + `<p:viewPr ` + presNS + ` lastView="sldView"><p:gridSpacing cx="76200" cy="76200"/></p:viewPr>`, ox + "presentationml.viewProps+xml"},
			{
				"ppt/presProps.xml", decl + `<p:presentationPr ` + presNS + `><p:showPr showNarration="1"/><p:clrMru><a:srgbClr val="FF0000"/></p:clrMru></p:presentationPr>`,
				ox + "presentationml.presProps+xml",
			},
			{"ppt/commentAuthors.xml", decl + `<p:cmAuthorLst ` + presNS + `><p:cmAuthor id="0" name="Ana" initials="A" lastIdx="1" clrIdx="0"/></p:cmAuthorLst>`, ox + "presentationml.commentAuthors+xml"},
			{"ppt/comments/comment1.xml", decl + `<p:cmLst ` + presNS + `><p:cm authorId="0" idx="1"><p:pos x="0" y="0"/><p:text>Fix</p:text></p:cm></p:cmLst>`, ox + "presentationml.comments+xml"},
		},
	}))
	deckParts := partsOf(d, []string{
		"/ppt/commentAuthors.xml", "/ppt/comments/comment1.xml", "/ppt/notesSlides/notesSlide1.xml",
		"/ppt/notesSlides/_rels/notesSlide1.xml.rels", "/ppt/slides/slide2.xml", "/ppt/slides/_rels/slide2.xml.rels",
		"/ppt/tags/tag1.xml", "/ppt/viewProps.xml",
	})
	deckRemoved := func() []m {
		return removed(removal{"/ppt/commentAuthors.xml", "comments", 1}, removal{"/ppt/comments/comment1.xml", "comments", 1},
			removal{"/ppt/notesSlides/notesSlide1.xml", "notes", 1}, removal{"/ppt/slides/slide2.xml", "hidden", 1},
			removal{"/ppt/tags/tag1.xml", "metadata", 1}, removal{"/ppt/viewProps.xml", "personal", 1}, removal{"/ppt/presProps.xml", "personal", 2},
			headers(deckParts))
	}
	deckRead := m{"valid": true, "problems": []any{}, "slides": []m{{
		"number": 1, "hidden": false, "layout": "Title and Content", "title": "Public",
		"shapes": []m{{"name": "Title 1", "placeholder": "title", "paragraphs": []m{{"text": "Public", "level": 0}}}}, "notes": []any{},
	}}, "images": []any{}}
	cases = append(cases, with(m{
		"note":  "a presentation with a hidden slide in a section, speaker notes, comments and comment authors, tags, view and presentation properties",
		"input": b64(d), "params": m{}, "extension": "pptx", "removed": deckRemoved(), "file": described(deckParts, deckRead),
	}, valid()))
	cases = append(cases, with(m{
		"note":  "the same presentation with random tracking identifiers: what is removed and read back does not change",
		"input": b64(d), "params": m{"randomize_ids": true}, "extension": "pptx", "removed": deckRemoved(), "file": described(deckParts, deckRead),
	}, valid()))
	return append(cases, badCases(plainDocx(), "word/document.xml", true)...)
}
