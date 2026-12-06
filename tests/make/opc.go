package main

import (
	"archive/zip"
	"bytes"
	"compress/zlib"
	"crypto/sha256"
	"encoding/binary"
	"encoding/hex"
	"fmt"
	"hash/crc32"
	"io"
	"slices"
	"strings"
	"unicode/utf16"
)

// Namespaces, relationship types and content types of ECMA-376 5th edition (ISO/IEC 29500) Parts 1 and 2, [MS-OFFMACRO2]
// and [MS-VSDX].
const (
	nsW     = "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
	nsR     = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
	nsA     = "http://schemas.openxmlformats.org/drawingml/2006/main"
	nsP     = "http://schemas.openxmlformats.org/presentationml/2006/main"
	nsS     = "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
	nsWP    = "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"
	nsPIC   = "http://schemas.openxmlformats.org/drawingml/2006/picture"
	nsMC    = "http://schemas.openxmlformats.org/markup-compatibility/2006"
	nsWPS   = "http://schemas.microsoft.com/office/word/2010/wordprocessingShape"
	nsV     = "urn:schemas-microsoft-com:vml"
	nsO     = "urn:schemas-microsoft-com:office:office"
	nsVisio = "http://schemas.microsoft.com/office/visio/2012/main"
	nsMath  = "http://schemas.openxmlformats.org/officeDocument/2006/math"
	rt      = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/"
	pkgRT   = "http://schemas.openxmlformats.org/package/2006/relationships/metadata/"
	msRT    = "http://schemas.microsoft.com/office/2006/relationships/"
	visioRT = "http://schemas.microsoft.com/visio/2010/relationships/"
	ox      = "application/vnd.openxmlformats-officedocument."
	decl    = `<?xml version="1.0" encoding="UTF-8" standalone="yes"?>` + "\n"
)

var wordNS = fmt.Sprintf(`xmlns:w="%s" xmlns:r="%s" xmlns:wp="%s" xmlns:a="%s" xmlns:pic="%s" xmlns:mc="%s" xmlns:wps="%s" xmlns:v="%s" xmlns:o="%s"`,
	nsW, nsR, nsWP, nsA, nsPIC, nsMC, nsWPS, nsV, nsO)

// png is a 1x1 RGB PNG of one colour (PNG specification, ISO/IEC 15948).
func png(r, g, b byte) []byte {
	chunk := func(t string, d []byte) []byte {
		c := append([]byte(t), d...)
		out := binary.BigEndian.AppendUint32(nil, uint32(len(d)))
		out = append(out, c...)
		return binary.BigEndian.AppendUint32(out, crc32.ChecksumIEEE(c))
	}
	var raw bytes.Buffer
	z, _ := zlib.NewWriterLevel(&raw, zlib.BestCompression)
	_, _ = z.Write([]byte{0, r, g, b})
	_ = z.Close()
	ihdr := binary.BigEndian.AppendUint32(nil, 1)
	ihdr = binary.BigEndian.AppendUint32(ihdr, 1)
	ihdr = append(ihdr, 8, 2, 0, 0, 0)
	return slices.Concat([]byte("\x89PNG\r\n\x1a\n"), chunk("IHDR", ihdr), chunk("IDAT", raw.Bytes()), chunk("IEND", nil))
}

var red, blue = png(255, 0, 0), png(0, 0, 255)

func sha(b []byte) string {
	s := sha256.Sum256(b)
	return hex.EncodeToString(s[:])
}

type rel struct {
	id, typ, target string
	external        bool
}

func rels(items ...rel) string {
	var b strings.Builder
	b.WriteString(decl + `<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">`)
	for _, r := range items {
		mode := ""
		if r.external {
			mode = ` TargetMode="External"`
		}
		fmt.Fprintf(&b, `<Relationship Id="%s" Type="%s" Target="%s"%s/>`, r.id, r.typ, r.target, mode)
	}
	b.WriteString("</Relationships>")
	return b.String()
}

type entry struct {
	name string
	data []byte
}

// parts keeps the parts of a package in the order they are added; setting a name again replaces its data in place.
type parts []entry

func (p *parts) set(name string, data any) {
	var b []byte
	switch d := data.(type) {
	case string:
		b = []byte(d)
	case []byte:
		b = d
	}
	if i := slices.IndexFunc(*p, func(e entry) bool { return e.name == name }); i >= 0 {
		(*p)[i].data = b
		return
	}
	*p = append(*p, entry{name, b})
}

type override struct{ name, contentType string }

// extra is a part added beside the generated ones, with its content type override when contentType is not empty.
type extra struct {
	name        string
	data        any
	contentType string
}

func addExtra(ps *parts, over *[]override, extras []extra) {
	for _, e := range extras {
		ps.set(e.name, e.data)
		if e.contentType != "" {
			*over = append(*over, override{e.name, e.contentType})
		}
	}
}

// dosEpoch is 1980-01-01 in the MS-DOS date of a ZIP header (APPNOTE.TXT 4.4.6); the time field 0 is 00:00:00.
// Set through the legacy fields, as zip.Writer adds an extended-timestamp extra field when Modified is set.
const dosEpoch = 1<<5 | 1

func header(name string) *zip.FileHeader {
	return &zip.FileHeader{Name: name, Method: zip.Deflate, ModifiedDate: dosEpoch} //nolint:staticcheck // see dosEpoch
}

func zipOf(headers []*zip.FileHeader, data [][]byte, comment string) []byte {
	var buf bytes.Buffer
	w := zip.NewWriter(&buf)
	for i, h := range headers {
		f, err := w.CreateHeader(h)
		if err != nil {
			panic(err)
		}
		if _, err := f.Write(data[i]); err != nil {
			panic(err)
		}
	}
	if comment != "" {
		if err := w.SetComment(comment); err != nil {
			panic(err)
		}
	}
	if err := w.Close(); err != nil {
		panic(err)
	}
	return buf.Bytes()
}

// rawZip packs the entries as given, for packages that break the rules.
func rawZip(entries []entry) []byte {
	hs := make([]*zip.FileHeader, len(entries))
	data := make([][]byte, len(entries))
	for i, e := range entries {
		hs[i], data[i] = header(e.name), e.data
	}
	return zipOf(hs, data, "")
}

type kv struct{ key, value string }

func pack(ps parts, over []override, defaults ...kv) []byte {
	d := append([]kv{{"rels", "application/vnd.openxmlformats-package.relationships+xml"}, {"xml", "application/xml"},
		{"png", "image/png"}, {"bin", "application/vnd.openxmlformats-officedocument.oleObject"}}, defaults...)
	var ct strings.Builder
	ct.WriteString(decl + `<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">`)
	for _, e := range d {
		fmt.Fprintf(&ct, `<Default Extension="%s" ContentType="%s"/>`, e.key, e.value)
	}
	for _, o := range over {
		fmt.Fprintf(&ct, `<Override PartName="/%s" ContentType="%s"/>`, o.name, o.contentType)
	}
	ct.WriteString("</Types>")
	return rawZip(append([]entry{{"[Content_Types].xml", []byte(ct.String())}}, ps...))
}

func entries(data []byte) []entry {
	z, err := zip.NewReader(bytes.NewReader(data), int64(len(data)))
	if err != nil {
		panic(err)
	}
	out := make([]entry, len(z.File))
	for i, f := range z.File {
		r, err := f.Open()
		if err != nil {
			panic(err)
		}
		b, err := io.ReadAll(r)
		if err != nil {
			panic(err)
		}
		out[i] = entry{f.Name, b}
	}
	return out
}

var styles = decl + `<w:styles ` + wordNS + `>` +
	`<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>` +
	`<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/>` +
	`<w:next w:val="Normal"/></w:style>` +
	`<w:style w:type="paragraph" w:styleId="Heading2"><w:name w:val="heading 2"/><w:basedOn w:val="Normal"/>` +
	`<w:pPr><w:outlineLvl w:val="1"/></w:pPr></w:style>` +
	`<w:style w:type="paragraph" w:styleId="Title"><w:name w:val="Title"/><w:basedOn w:val="Normal"/></w:style>` +
	`<w:style w:type="paragraph" w:styleId="ListBullet"><w:name w:val="List Bullet"/><w:basedOn w:val="Normal"/>` +
	`<w:pPr><w:numPr><w:numId w:val="1"/></w:numPr></w:pPr></w:style>` +
	`<w:style w:type="character" w:styleId="Secret"><w:name w:val="Secret"/><w:rPr><w:vanish/></w:rPr></w:style>` +
	`</w:styles>`

var cyclicStyles = strings.Replace(styles, "</w:styles>", `<w:style w:type="paragraph" w:styleId="A"><w:name w:val="A"/><w:basedOn w:val="B"/></w:style>`+
	`<w:style w:type="paragraph" w:styleId="B"><w:name w:val="B"/><w:basedOn w:val="A"/></w:style></w:styles>`, 1)

var numbering = decl + `<w:numbering ` + wordNS + `>` +
	`<w:abstractNum w:abstractNumId="0"><w:nsid w:val="11111111"/><w:lvl w:ilvl="0"><w:start w:val="1"/>` +
	`<w:numFmt w:val="bullet"/><w:lvlText w:val="•"/></w:lvl><w:lvl w:ilvl="1"><w:start w:val="1"/>` +
	`<w:numFmt w:val="bullet"/><w:lvlText w:val="o"/></w:lvl></w:abstractNum>` +
	`<w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num></w:numbering>`

const docCT = ox + "wordprocessingml.document.main+xml"

type named struct{ name, xml string }

type media struct {
	name string
	data []byte
}

// word describes a Word package: Body is the XML inside w:body; Styles is the styles part unless NoStyles.
type word struct {
	Body                                               string
	Styles                                             string
	NoStyles                                           bool
	Numbering, Comments, Footnotes, Endnotes, Settings string
	Headers, Footers                                   []named
	Media                                              []media
	DocRels, RootRels                                  []rel
	Core, App, Custom                                  *string
	MainCT                                             string
	Extra                                              []extra
	Strict, NoSect                                     bool
}

func docx(d word) []byte {
	ns, relType := wordNS, rt
	if d.Strict {
		ns = strings.Replace(ns, "schemas.openxmlformats.org/wordprocessingml/2006/main", "purl.oclc.org/ooxml/wordprocessingml/main", 1)
		ns = strings.Replace(ns, "schemas.openxmlformats.org/officeDocument/2006/relationships", "purl.oclc.org/ooxml/officeDocument/relationships", 1)
		relType = "http://purl.oclc.org/ooxml/officeDocument/relationships/"
	}
	sect := ""
	if !d.NoSect {
		var b strings.Builder
		b.WriteString("<w:sectPr>")
		for i := range d.Headers {
			fmt.Fprintf(&b, `<w:headerReference w:type="default" r:id="h%d"/>`, i)
		}
		for i := range d.Footers {
			fmt.Fprintf(&b, `<w:footerReference w:type="default" r:id="f%d"/>`, i)
		}
		b.WriteString(`<w:pgSz w:w="11906" w:h="16838"/></w:sectPr>`)
		sect = b.String()
	}
	mainCT := d.MainCT
	if mainCT == "" {
		mainCT = docCT
	}
	var ps parts
	ps.set("word/document.xml", decl+`<w:document `+ns+` mc:Ignorable="wps"><w:body>`+d.Body+sect+`</w:body></w:document>`)
	over := []override{{"word/document.xml", mainCT}}
	var drels []rel
	st := d.Styles
	if st == "" && !d.NoStyles {
		st = styles
	}
	if st != "" {
		ps.set("word/styles.xml", st)
		over = append(over, override{"word/styles.xml", ox + "wordprocessingml.styles+xml"})
		drels = append(drels, rel{"rStyles", relType + "styles", "styles.xml", false})
	}
	for _, p := range []struct{ name, xml, kind string }{
		{"numbering.xml", d.Numbering, "numbering"}, {"comments.xml", d.Comments, "comments"},
		{"footnotes.xml", d.Footnotes, "footnotes"}, {"endnotes.xml", d.Endnotes, "endnotes"}, {"settings.xml", d.Settings, "settings"},
	} {
		if p.xml != "" {
			ps.set("word/"+p.name, p.xml)
			over = append(over, override{"word/" + p.name, ox + "wordprocessingml." + p.kind + "+xml"})
			drels = append(drels, rel{"r" + p.kind, relType + p.kind, p.name, false})
		}
	}
	for i, h := range d.Headers {
		ps.set("word/"+h.name, h.xml)
		over = append(over, override{"word/" + h.name, ox + "wordprocessingml.header+xml"})
		drels = append(drels, rel{fmt.Sprintf("h%d", i), relType + "header", h.name, false})
	}
	for i, f := range d.Footers {
		ps.set("word/"+f.name, f.xml)
		over = append(over, override{"word/" + f.name, ox + "wordprocessingml.footer+xml"})
		drels = append(drels, rel{fmt.Sprintf("f%d", i), relType + "footer", f.name, false})
	}
	for _, m := range d.Media {
		ps.set("word/media/"+m.name, m.data)
	}
	drels = append(drels, d.DocRels...)
	ps.set("word/_rels/document.xml.rels", rels(drels...))
	roots := []rel{{"rId1", relType + "officeDocument", "word/document.xml", false}}
	for _, p := range []struct {
		xml               *string
		name, ct, id, typ string
	}{
		{d.Core, "docProps/core.xml", "application/vnd.openxmlformats-package.core-properties+xml", "rId2", pkgRT + "core-properties"},
		{d.App, "docProps/app.xml", ox + "extended-properties+xml", "rId3", rt + "extended-properties"},
		{d.Custom, "docProps/custom.xml", ox + "custom-properties+xml", "rId4", rt + "custom-properties"},
	} {
		if p.xml != nil {
			ps.set(p.name, *p.xml)
			over = append(over, override{p.name, p.ct})
			roots = append(roots, rel{p.id, p.typ, p.name, false})
		}
	}
	roots = append(roots, d.RootRels...)
	ps.set("_rels/.rels", rels(roots...))
	addExtra(&ps, &over, d.Extra)
	return pack(ps, over, kv{"jpeg", "image/jpeg"})
}

func ptr(s string) *string { return &s }

func coreXML(fields ...kv) string {
	var b strings.Builder
	for _, f := range fields {
		fmt.Fprintf(&b, "<%s>%s</%s>", f.key, f.value, f.key)
	}
	return decl + `<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" ` +
		`xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:dcterms="http://purl.org/dc/terms/" ` +
		`xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance">` + b.String() + `</cp:coreProperties>`
}

// xsheet is one sheet of a workbook: XML empty for a chartsheet; Kind worksheet, chartsheet or xlMacrosheet.
type xsheet struct{ Name, XML, State, Kind string }

type book struct {
	Sheets                    []xsheet
	Strings                   []string
	Styles, Names, WorkbookPr string
	ExtraWB                   string
	ExtraRels, RootRels       []rel
	Extra                     []extra
	MainCT                    string
	SheetRels                 map[int][]rel
}

func xlsx(d book) []byte {
	var ps parts
	var over []override
	var wrels []rel
	var sheets strings.Builder
	for i, s := range d.Sheets {
		i++
		state := ""
		if s.State != "" {
			state = fmt.Sprintf(` state="%s"`, s.State)
		}
		fmt.Fprintf(&sheets, `<sheet name="%s" sheetId="%d"%s r:id="s%d"/>`, s.Name, i, state, i)
		folder := map[string]string{"worksheet": "worksheets", "chartsheet": "chartsheets", "xlMacrosheet": "macrosheets"}[s.Kind]
		fname := fmt.Sprintf("%s/sheet%d.xml", folder, i)
		typ := rt + s.Kind
		if s.Kind == "xlMacrosheet" {
			typ = msRT + s.Kind
		}
		wrels = append(wrels, rel{fmt.Sprintf("s%d", i), typ, fname, false})
		x := s.XML
		if x == "" {
			x = decl + `<chartsheet xmlns="` + nsS + `" xmlns:r="` + nsR + `"><sheetPr/></chartsheet>`
		}
		ps.set("xl/"+fname, x)
		over = append(over, override{"xl/" + fname, map[string]string{
			"worksheet": ox + "spreadsheetml.worksheet+xml", "chartsheet": ox + "spreadsheetml.chartsheet+xml",
			"xlMacrosheet": "application/vnd.ms-excel.macrosheet+xml",
		}[s.Kind]})
		if r, ok := d.SheetRels[i]; ok {
			ps.set(fmt.Sprintf("xl/%s/_rels/sheet%d.xml.rels", folder, i), rels(r...))
		}
	}
	if len(d.Strings) > 0 {
		var sst strings.Builder
		for _, s := range d.Strings {
			if strings.HasPrefix(s, "<si>") {
				sst.WriteString(s)
			} else {
				fmt.Fprintf(&sst, `<si><t xml:space="preserve">%s</t></si>`, s)
			}
		}
		ps.set("xl/sharedStrings.xml", fmt.Sprintf(`%s<sst xmlns="%s" count="%d" uniqueCount="%d">%s</sst>`, decl, nsS, len(d.Strings), len(d.Strings), sst.String()))
		over = append(over, override{"xl/sharedStrings.xml", ox + "spreadsheetml.sharedStrings+xml"})
		wrels = append(wrels, rel{"rSst", rt + "sharedStrings", "sharedStrings.xml", false})
	}
	if d.Styles != "" {
		ps.set("xl/styles.xml", d.Styles)
		over = append(over, override{"xl/styles.xml", ox + "spreadsheetml.styles+xml"})
		wrels = append(wrels, rel{"rStyles", rt + "styles", "styles.xml", false})
	}
	wrels = append(wrels, d.ExtraRels...)
	mainCT := d.MainCT
	if mainCT == "" {
		mainCT = ox + "spreadsheetml.sheet.main+xml"
	}
	workbook := entry{"xl/workbook.xml", []byte(fmt.Sprintf(`%s<workbook xmlns="%s" xmlns:r="%s">%s<sheets>%s</sheets>%s%s</workbook>`,
		decl, nsS, nsR, d.WorkbookPr, sheets.String(), d.Names, d.ExtraWB))}
	over = append(over, override{"xl/workbook.xml", mainCT})
	ps.set("xl/_rels/workbook.xml.rels", rels(wrels...))
	ps.set("_rels/.rels", rels(append([]rel{{"rId1", rt + "officeDocument", "xl/workbook.xml", false}}, d.RootRels...)...))
	addExtra(&ps, &over, d.Extra)
	return pack(append(parts{workbook}, ps...), over)
}

func sheet(rows string) string { return sheetWith("", rows, "") }

func sheetWith(before, rows, after string) string {
	return decl + `<worksheet xmlns="` + nsS + `" xmlns:r="` + nsR + `">` + before + `<sheetData>` + rows + `</sheetData>` + after + `</worksheet>`
}

func oneSheet() []byte { return xlsx(book{Sheets: []xsheet{{"S", sheet(""), "", "worksheet"}}}) }

var presNS = fmt.Sprintf(`xmlns:a="%s" xmlns:r="%s" xmlns:p="%s"`, nsA, nsR, nsP)

// slide is one slide: XML is the inner XML of p:spTree; Notes nil for none (an empty list makes an empty notes slide).
type slide struct {
	XML    string
	Hidden bool
	Notes  []string
	Rels   []rel
	Tail   string
}

type deck struct {
	Slides    []slide
	Media     []media
	PresExtra string
	PresRels  []rel
	Extra     []extra
}

func pptx(d deck) []byte {
	var ps parts
	var over []override
	prels := []rel{{"rMaster", rt + "slideMaster", "slideMasters/slideMaster1.xml", false}}
	var ids strings.Builder
	ps.set("ppt/slideMasters/slideMaster1.xml", decl+`<p:sldMaster `+presNS+`><p:cSld><p:spTree/></p:cSld>`+
		`<p:sldLayoutIdLst><p:sldLayoutId id="2147483649" r:id="rL"/></p:sldLayoutIdLst></p:sldMaster>`)
	over = append(over, override{"ppt/slideMasters/slideMaster1.xml", ox + "presentationml.slideMaster+xml"})
	ps.set("ppt/slideMasters/_rels/slideMaster1.xml.rels", rels(rel{"rL", rt + "slideLayout", "../slideLayouts/slideLayout1.xml", false}))
	ps.set("ppt/slideLayouts/slideLayout1.xml", decl+`<p:sldLayout `+presNS+`><p:cSld name="Title and Content"><p:spTree/></p:cSld></p:sldLayout>`)
	over = append(over, override{"ppt/slideLayouts/slideLayout1.xml", ox + "presentationml.slideLayout+xml"})
	ps.set("ppt/slideLayouts/_rels/slideLayout1.xml.rels", rels(rel{"rM", rt + "slideMaster", "../slideMasters/slideMaster1.xml", false}))
	for i, s := range d.Slides {
		i++
		show := ""
		if s.Hidden {
			show = ` show="0"`
		}
		ps.set(fmt.Sprintf("ppt/slides/slide%d.xml", i), fmt.Sprintf(`%s<p:sld %s%s><p:cSld><p:spTree>%s</p:spTree></p:cSld>%s</p:sld>`, decl, presNS, show, s.XML, s.Tail))
		over = append(over, override{fmt.Sprintf("ppt/slides/slide%d.xml", i), ox + "presentationml.slide+xml"})
		srels := append([]rel{{"rLayout", rt + "slideLayout", "../slideLayouts/slideLayout1.xml", false}}, s.Rels...)
		if s.Notes != nil {
			var paras strings.Builder
			for _, t := range s.Notes {
				fmt.Fprintf(&paras, "<a:p><a:r><a:t>%s</a:t></a:r></a:p>", t)
			}
			ps.set(fmt.Sprintf("ppt/notesSlides/notesSlide%d.xml", i), decl+`<p:notes `+presNS+`><p:cSld><p:spTree>`+
				`<p:sp><p:nvSpPr><p:cNvPr id="2" name="Slide Image"/><p:cNvSpPr/><p:nvPr><p:ph type="sldImg"/></p:nvPr></p:nvSpPr></p:sp>`+
				`<p:sp><p:nvSpPr><p:cNvPr id="3" name="Notes"/><p:cNvSpPr/><p:nvPr><p:ph type="body" idx="1"/></p:nvPr></p:nvSpPr>`+
				`<p:txBody><a:bodyPr/>`+paras.String()+`</p:txBody></p:sp></p:spTree></p:cSld></p:notes>`)
			over = append(over, override{fmt.Sprintf("ppt/notesSlides/notesSlide%d.xml", i), ox + "presentationml.notesSlide+xml"})
			ps.set(fmt.Sprintf("ppt/notesSlides/_rels/notesSlide%d.xml.rels", i), rels(rel{"rS", rt + "slide", fmt.Sprintf("../slides/slide%d.xml", i), false}))
			srels = append(srels, rel{"rNotes", rt + "notesSlide", fmt.Sprintf("../notesSlides/notesSlide%d.xml", i), false})
		}
		ps.set(fmt.Sprintf("ppt/slides/_rels/slide%d.xml.rels", i), rels(srels...))
		prels = append(prels, rel{fmt.Sprintf("rS%d", i), rt + "slide", fmt.Sprintf("slides/slide%d.xml", i), false})
		fmt.Fprintf(&ids, `<p:sldId id="%d" r:id="rS%d"/>`, 255+i, i)
	}
	for _, m := range d.Media {
		ps.set("ppt/media/"+m.name, m.data)
	}
	prels = append(prels, d.PresRels...)
	ps.set("ppt/presentation.xml", decl+`<p:presentation `+presNS+`><p:sldMasterIdLst><p:sldMasterId id="2147483648" r:id="rMaster"/>`+
		`</p:sldMasterIdLst><p:sldIdLst>`+ids.String()+`</p:sldIdLst><p:sldSz cx="9144000" cy="6858000"/>`+d.PresExtra+`</p:presentation>`)
	over = append(over, override{"ppt/presentation.xml", ox + "presentationml.presentation.main+xml"})
	ps.set("ppt/_rels/presentation.xml.rels", rels(prels...))
	ps.set("_rels/.rels", rels(rel{"rId1", rt + "officeDocument", "ppt/presentation.xml", false}))
	addExtra(&ps, &over, d.Extra)
	return pack(ps, over)
}

type textPara struct {
	text  string
	level int
}

// sp is a text shape; ph is the placeholder type, obj for a content placeholder.
func sp(id int, name string, paras []textPara, ph string) string {
	phx := ""
	switch ph {
	case "":
	case "obj":
		phx = `<p:ph idx="1"/>`
	default:
		phx = fmt.Sprintf(`<p:ph type="%s"/>`, ph)
	}
	var body strings.Builder
	for _, p := range paras {
		lvl := ""
		if p.level != 0 {
			lvl = fmt.Sprintf(`<a:pPr lvl="%d"/>`, p.level)
		}
		fmt.Fprintf(&body, `<a:p>%s<a:r><a:t>%s</a:t></a:r></a:p>`, lvl, p.text)
	}
	return fmt.Sprintf(`<p:sp><p:nvSpPr><p:cNvPr id="%d" name="%s"/><p:cNvSpPr/><p:nvPr>%s</p:nvPr></p:nvSpPr><p:spPr/>`+
		`<p:txBody><a:bodyPr/>%s</p:txBody></p:sp>`, id, name, phx, body.String())
}

type vpage struct {
	name       string
	background bool
	contents   string
}

type vmaster struct{ id, name, shapes string }

func vsdx(pages []vpage, masters []vmaster) []byte {
	var ps parts
	ps.set("visio/document.xml", decl+`<VisioDocument xmlns="`+nsVisio+`" xmlns:r="`+nsR+`"/>`)
	over := []override{{"visio/document.xml", "application/vnd.ms-visio.drawing.main+xml"}}
	drels := []rel{{"rPages", visioRT + "pages", "pages/pages.xml", false}}
	var plist strings.Builder
	var prels []rel
	for i, p := range pages {
		i++
		bg := ""
		if p.background {
			bg = ` Background="1"`
		}
		fmt.Fprintf(&plist, `<Page ID="%d" NameU="%s" Name="%s"%s><Rel r:id="p%d"/></Page>`, i-1, p.name, p.name, bg, i)
		prels = append(prels, rel{fmt.Sprintf("p%d", i), visioRT + "page", fmt.Sprintf("page%d.xml", i), false})
		ps.set(fmt.Sprintf("visio/pages/page%d.xml", i), decl+`<PageContents xmlns="`+nsVisio+`" xmlns:r="`+nsR+`">`+p.contents+`</PageContents>`)
		over = append(over, override{fmt.Sprintf("visio/pages/page%d.xml", i), "application/vnd.ms-visio.page+xml"})
	}
	ps.set("visio/pages/pages.xml", decl+`<Pages xmlns="`+nsVisio+`" xmlns:r="`+nsR+`">`+plist.String()+`</Pages>`)
	over = append(over, override{"visio/pages/pages.xml", "application/vnd.ms-visio.pages+xml"})
	ps.set("visio/pages/_rels/pages.xml.rels", rels(prels...))
	if len(masters) > 0 {
		var mlist strings.Builder
		var mrels []rel
		for i, m := range masters {
			i++
			fmt.Fprintf(&mlist, `<Master ID="%s" NameU="%s" Name="%s"><Rel r:id="m%d"/></Master>`, m.id, m.name, m.name, i)
			mrels = append(mrels, rel{fmt.Sprintf("m%d", i), visioRT + "master", fmt.Sprintf("master%d.xml", i), false})
			ps.set(fmt.Sprintf("visio/masters/master%d.xml", i), decl+`<MasterContents xmlns="`+nsVisio+`" xmlns:r="`+nsR+`"><Shapes>`+m.shapes+`</Shapes></MasterContents>`)
			over = append(over, override{fmt.Sprintf("visio/masters/master%d.xml", i), "application/vnd.ms-visio.master+xml"})
		}
		ps.set("visio/masters/masters.xml", decl+`<Masters xmlns="`+nsVisio+`" xmlns:r="`+nsR+`">`+mlist.String()+`</Masters>`)
		over = append(over, override{"visio/masters/masters.xml", "application/vnd.ms-visio.masters+xml"})
		ps.set("visio/masters/_rels/masters.xml.rels", rels(mrels...))
		drels = append(drels, rel{"rMasters", visioRT + "masters", "masters/masters.xml", false})
	}
	ps.set("visio/_rels/document.xml.rels", rels(drels...))
	ps.set("_rels/.rels", rels(rel{"rId1", visioRT + "document", "visio/document.xml", false}))
	return pack(ps, over)
}

// wpx is a paragraph with a style, more paragraph properties and its runs.
func wpx(style, ppr, runs string) string {
	p := ppr
	if style != "" {
		p = fmt.Sprintf(`<w:pStyle w:val="%s"/>`, style) + ppr
	}
	if p != "" {
		p = "<w:pPr>" + p + "</w:pPr>"
	}
	return "<w:p>" + p + runs + "</w:p>"
}

func wp(text string) string { return wpx("", "", run(text)) }

func wpStyle(text, style string) string { return wpx(style, "", run(text)) }

func wpRuns(runs string) string { return wpx("", "", runs) }

func run(text string) string { return runPr(text, "") }

func runPr(text, rpr string) string {
	if text == "" {
		return ""
	}
	if rpr != "" {
		rpr = "<w:rPr>" + rpr + "</w:rPr>"
	}
	return `<w:r>` + rpr + `<w:t xml:space="preserve">` + text + `</w:t></w:r>`
}

func tc(inner, tcpr string) string {
	if tcpr != "" {
		tcpr = "<w:tcPr>" + tcpr + "</w:tcPr>"
	}
	return "<w:tc>" + tcpr + inner + "</w:tc>"
}

// cfb is the header of an OLE compound file ([MS-CFB] 2.2) and 504 zero bytes.
func cfb() []byte { return append(mustHex("D0CF11E0A1B11AE1"), make([]byte, 504)...) }

func mustHex(s string) []byte {
	b, err := hex.DecodeString(s)
	if err != nil {
		panic(err)
	}
	return b
}

type badFile struct {
	note    string
	data    []byte
	problem string
}

// badFiles are files that break the package rules, made from a sample package of the operation's kind and its main
// part.
func badFiles(sample []byte, main string) []badFile {
	es := entries(sample)
	var doc []byte
	for _, e := range es {
		if e.name == main {
			doc = e.data
		}
	}
	mapMain := func(f func([]byte) []byte) []entry {
		out := make([]entry, len(es))
		for i, e := range es {
			out[i] = e
			if e.name == main {
				out[i].data = f(e.data)
			}
		}
		return out
	}
	withDTD := mapMain(func(d []byte) []byte {
		root := bytes.Index(d, []byte("?>")) + 2
		return append([]byte(`<?xml version="1.0"?>`+"\n"+`<!DOCTYPE r [<!ENTITY x SYSTEM "file:///etc/passwd">]>`), d[root:]...)
	})
	broken := mapMain(func(d []byte) []byte { return d[:bytes.LastIndex(d, []byte("</"))] })
	traversal := append(slices.Clone(es), entry{"../evil.xml", []byte("<x/>")})
	dup := append(slices.Clone(es), entry{strings.ToUpper(main), doc})
	missing := slices.DeleteFunc(slices.Clone(es), func(e entry) bool { return e.name == main })
	bomb := append(slices.Clone(es), entry{strings.Split(main, "/")[0] + "/media/zeros.bin", make([]byte, 2<<20)})
	huge := rawZip(es)
	i := bytes.Index(huge, []byte("PK\x01\x02"))
	binary.LittleEndian.PutUint32(huge[i+24:], 300_000_000)
	var enc []byte
	for _, u := range utf16.Encode([]rune("EncryptedPackage")) {
		enc = binary.LittleEndian.AppendUint16(enc, u)
	}
	return []badFile{
		{"text, not a package", []byte("hello, world"), "not_package"},
		{"binary Word document (OLE compound file)", cfb(), "legacy"},
		{"password-protected document", slices.Concat(cfb(), enc, make([]byte, 64)), "encrypted"},
		{"part name with ..", rawZip(traversal), "part_name"},
		{"part names equal but for case", rawZip(dup), "part_name"},
		{"XML part with a DOCTYPE and an external entity", rawZip(withDTD), "dtd"},
		{"XML that does not parse", rawZip(broken), "malformed"},
		{"main part missing", rawZip(missing), "malformed"},
		{"a part inflating 1000 times past 1 MiB", rawZip(bomb), "ratio"},
		{"a part declaring 300000000 bytes", huge, "too_large"},
	}
}

func plainDocx() []byte { return docx(word{Body: wp("x")}) }
