package ops

import (
	"crypto/sha256"
	"encoding/base64"
	"encoding/hex"
	"slices"
	"strconv"
	"strings"

	"github.com/ZhijieGears/office/gen"
)

const NsMath = "http://schemas.openxmlformats.org/officeDocument/2006/math"

type wordStyle struct {
	basedOn string
	outline int
	name    string
	numID   string
	ilvl    int
}

type wordStyles struct {
	byID         map[string]wordStyle
	defaultParaS string
}

func loadWordStyles(p *Package, main string) (wordStyles, error) {
	ws := wordStyles{byID: map[string]wordStyle{}}
	rels, err := p.RelsByKind(main, "styles")
	if err != nil || len(rels) == 0 || !p.Has(rels[0].Part) {
		return ws, err
	}
	b, err := p.Read(rels[0].Part)
	if err != nil {
		return ws, err
	}
	doc, err := ParseXML(b)
	if err != nil {
		return ws, err
	}
	for _, s := range doc.Root().Elems() {
		if !s.Is(NsW, "style") || s.Attr(NsW, "type") != "paragraph" {
			continue
		}
		id := s.Attr(NsW, "styleId")
		st := wordStyle{outline: -1}
		st.basedOn, _ = s.Val(NsW, "basedOn")
		st.name, _ = s.Val(NsW, "name")
		ppr := s.Child(NsW, "pPr")
		if v, ok := ppr.Val(NsW, "outlineLvl"); ok {
			if n, err := strconv.Atoi(v); err == nil {
				st.outline = n
			}
		}
		if np := ppr.Child(NsW, "numPr"); np != nil {
			st.numID, _ = np.Val(NsW, "numId")
			if v, ok := np.Val(NsW, "ilvl"); ok {
				st.ilvl, _ = strconv.Atoi(v)
			}
		}
		ws.byID[id] = st
		if d := s.Attr(NsW, "default"); d == "1" || d == "true" || d == "on" {
			ws.defaultParaS = id
		}
	}
	return ws, nil
}

// heading follows the style chain: the outline level (0 to 8 are levels 1 to 9, 9 is body text, ISO/IEC 29500-1
// 17.3.1.20), else a built-in heading style name ("heading 1" to "heading 9").
func (ws wordStyles) heading(id string) int {
	for range 20 {
		st, ok := ws.byID[id]
		if !ok {
			return 0
		}
		if st.outline >= 0 {
			if st.outline <= 8 {
				return st.outline + 1
			}
			return 0
		}
		if lvl, ok := strings.CutPrefix(strings.ToLower(st.name), "heading "); ok {
			if n, err := strconv.Atoi(lvl); err == nil && n >= 1 && n <= 9 {
				return n
			}
		}
		id = st.basedOn
	}
	return 0
}

func (ws wordStyles) numbering(id string) (string, int) {
	for range 20 {
		st, ok := ws.byID[id]
		if !ok {
			return "", 0
		}
		if st.numID != "" {
			return st.numID, st.ilvl
		}
		id = st.basedOn
	}
	return "", 0
}

type docxReader struct {
	p        *Package
	styles   wordStyles
	rels     map[string]map[string]Rel
	images   []gen.Image
	seen     map[string]bool
	withData bool
	revs     []gen.Revision
	anchors  map[string]*strings.Builder
	open     []string
}

type paraAcc struct {
	text     strings.Builder
	images   []gen.ImageRef
	comments []string
	extra    []gen.Block
}

func ReadDocx(data []byte, l Limits, images bool) gen.DocxResult {
	res, err := readDocx(data, l, images)
	if err != nil {
		return gen.DocxResult{Valid: false, Problems: []gen.FileProblem{ProblemOf(err)}}
	}
	return res
}

func readDocx(data []byte, l Limits, images bool) (gen.DocxResult, error) {
	p, main, err := OpenKind(data, l, KindWord)
	if err != nil {
		return gen.DocxResult{}, err
	}
	r := &docxReader{p: p, rels: map[string]map[string]Rel{}, seen: map[string]bool{}, withData: images, anchors: map[string]*strings.Builder{}}
	if r.styles, err = loadWordStyles(p, main); err != nil {
		return gen.DocxResult{}, err
	}
	doc, err := r.parse(main)
	if err != nil {
		return gen.DocxResult{}, err
	}
	body := doc.Root().Child(NsW, "body")
	if body == nil {
		return gen.DocxResult{}, fileErr(ProblemMalformed, "no body")
	}
	res := gen.DocxResult{Valid: true, Problems: []gen.FileProblem{}}
	if res.Body, err = r.blocks(main, body); err != nil {
		return res, err
	}
	mainRels, err := r.relsOf(main)
	if err != nil {
		return res, err
	}
	var hdrs, ftrs []string
	for _, s := range doc.Root().Find(NsW, "sectPr") {
		if s.Parent.Is(NsW, "sectPrChange") {
			continue
		}
		for _, ref := range s.Elems() {
			rel, ok := mainRels[ref.Attr(NsR, "id")]
			if !ok || rel.External {
				continue
			}
			switch {
			case ref.Is(NsW, "headerReference") && !slices.Contains(hdrs, rel.Part):
				hdrs = append(hdrs, rel.Part)
			case ref.Is(NsW, "footerReference") && !slices.Contains(ftrs, rel.Part):
				ftrs = append(ftrs, rel.Part)
			}
		}
	}
	if res.Headers, err = r.stories(hdrs); err != nil {
		return res, err
	}
	if res.Footers, err = r.stories(ftrs); err != nil {
		return res, err
	}
	if res.Footnotes, err = r.notes(main, "footnotes", "footnote"); err != nil {
		return res, err
	}
	if res.Endnotes, err = r.notes(main, "endnotes", "endnote"); err != nil {
		return res, err
	}
	if res.Comments, err = r.comments(main); err != nil {
		return res, err
	}
	res.Revisions = r.revs
	if res.Revisions == nil {
		res.Revisions = []gen.Revision{}
	}
	res.Images = r.images
	if res.Images == nil {
		res.Images = []gen.Image{}
	}
	return res, nil
}

func (r *docxReader) parse(part string) (*Node, error) {
	b, err := r.p.Read(part)
	if err != nil {
		return nil, err
	}
	return ParseXML(b)
}

func (r *docxReader) relsOf(part string) (map[string]Rel, error) {
	if m, ok := r.rels[part]; ok {
		return m, nil
	}
	rels, err := r.p.Rels(part)
	if err != nil {
		return nil, err
	}
	m := map[string]Rel{}
	for _, rel := range rels {
		m[rel.ID] = rel
	}
	r.rels[part] = m
	return m, nil
}

func (r *docxReader) stories(parts []string) ([]gen.Story, error) {
	out := []gen.Story{}
	for _, part := range parts {
		if !r.p.Has(part) {
			continue
		}
		doc, err := r.parse(part)
		if err != nil {
			return nil, err
		}
		blocks, err := r.blocks(part, doc.Root())
		if err != nil {
			return nil, err
		}
		out = append(out, gen.Story{Part: part, Blocks: blocks})
	}
	return out, nil
}

func (r *docxReader) notes(main, kind, elem string) ([]gen.Note, error) {
	out := []gen.Note{}
	rels, err := r.p.RelsByKind(main, kind)
	if err != nil || len(rels) == 0 || !r.p.Has(rels[0].Part) {
		return out, err
	}
	doc, err := r.parse(rels[0].Part)
	if err != nil {
		return nil, err
	}
	for _, n := range doc.Root().Elems() {
		if !n.Is(NsW, elem) {
			continue
		}
		if t := n.Attr(NsW, "type"); t != "" && t != "normal" {
			continue
		}
		blocks, err := r.blocks(rels[0].Part, n)
		if err != nil {
			return nil, err
		}
		out = append(out, gen.Note{ID: n.Attr(NsW, "id"), Blocks: blocks})
	}
	return out, nil
}

func (r *docxReader) comments(main string) ([]gen.Comment, error) {
	out := []gen.Comment{}
	rels, err := r.p.RelsByKind(main, "comments")
	if err != nil || len(rels) == 0 || !r.p.Has(rels[0].Part) {
		return out, err
	}
	doc, err := r.parse(rels[0].Part)
	if err != nil {
		return nil, err
	}
	for _, n := range doc.Root().Elems() {
		if !n.Is(NsW, "comment") {
			continue
		}
		blocks, err := r.blocks(rels[0].Part, n)
		if err != nil {
			return nil, err
		}
		var lines []string
		for _, b := range blocks {
			if b.Type == gen.BlockTypeParagraph {
				lines = append(lines, b.Text.Value)
			}
		}
		id := n.Attr(NsW, "id")
		c := gen.Comment{ID: id, Text: strings.Join(lines, "\n")}
		c.Author = optStr(n.Attr(NsW, "author"))
		c.Initials = optStr(n.Attr(NsW, "initials"))
		c.Date = optStr(n.Attr(NsW, "date"))
		if a, ok := r.anchors[id]; ok {
			c.Anchor = gen.NewOptString(strings.TrimRight(a.String(), "\n"))
		}
		out = append(out, c)
	}
	return out, nil
}

func optStr(s string) gen.OptString {
	if s == "" {
		return gen.OptString{}
	}
	return gen.NewOptString(s)
}

func (r *docxReader) blocks(part string, n *Node) ([]gen.Block, error) {
	out := []gen.Block{}
	var carry *paraAcc
	var walk func(n *Node) error
	walk = func(n *Node) error {
		for _, c := range n.Children {
			switch {
			case c.Is(NsW, "p"):
				acc := carry
				if acc == nil {
					acc = &paraAcc{}
				}
				carry = nil
				if err := r.inline(part, c, acc, false); err != nil {
					return err
				}
				ppr := c.Child(NsW, "pPr")
				if r.paraRevisions(ppr) {
					carry = acc
					continue
				}
				out = append(out, r.paragraph(ppr, acc))
				out = append(out, acc.extra...)
				r.paragraphEnd()
			case c.Is(NsW, "tbl"):
				t, err := r.table(part, c)
				if err != nil {
					return err
				}
				out = append(out, t)
			case c.Is(NsW, "sdt"):
				if err := walk(c.Child(NsW, "sdtContent")); err != nil {
					return err
				}
			case c.Is(NsW, "customXml"):
				if err := walk(c); err != nil {
					return err
				}
			case c.Is(NsW, "commentRangeStart"), c.Is(NsW, "commentRangeEnd"):
				r.commentRange(c, nil)
			}
		}
		return nil
	}
	if n != nil {
		if err := walk(n); err != nil {
			return nil, err
		}
	}
	if carry != nil {
		out = append(out, r.paragraph(nil, carry))
		out = append(out, carry.extra...)
	}
	return out, nil
}

func (r *docxReader) paraRevisions(ppr *Node) bool {
	if ppr == nil {
		return false
	}
	deleted := false
	for _, c := range ppr.Elems() {
		switch {
		case c.Is(NsW, "pPrChange"):
			r.rev(RevParagraph, c, "")
		case c.Is(NsW, "rPr"):
			if m := c.Child(NsW, "ins"); m != nil {
				r.rev(RevParagraphMark, m, "")
			}
			if m := c.Child(NsW, "del"); m != nil {
				r.rev(RevParagraphMark, m, "")
				deleted = true
			}
		case c.Is(NsW, "sectPr"):
			if m := c.Child(NsW, "sectPrChange"); m != nil {
				r.rev(RevSection, m, "")
			}
		case c.Is(NsW, "numPr"):
			if m := c.Child(NsW, "numberingChange"); m != nil {
				r.rev(RevNumbering, m, "")
			}
		}
	}
	return deleted
}

func (r *docxReader) paragraph(ppr *Node, acc *paraAcc) gen.Block {
	b := gen.Block{Type: gen.BlockTypeParagraph, Text: gen.NewOptString(acc.text.String())}
	style, _ := ppr.Val(NsW, "pStyle")
	if style == "" {
		style = r.styles.defaultParaS
	}
	b.Style = optStr(style)
	level := 0
	if v, ok := ppr.Val(NsW, "outlineLvl"); ok {
		if n, err := strconv.Atoi(v); err == nil && n <= 8 {
			level = n + 1
		}
	} else {
		level = r.styles.heading(style)
	}
	if level > 0 {
		b.Heading = gen.NewOptInt(level)
	}
	numID, ilvl := r.styles.numbering(style)
	if np := ppr.Child(NsW, "numPr"); np != nil {
		if v, ok := np.Val(NsW, "numId"); ok {
			numID = v
		}
		if v, ok := np.Val(NsW, "ilvl"); ok {
			ilvl, _ = strconv.Atoi(v)
		}
	}
	if numID != "" && numID != "0" && ilvl >= 0 && ilvl <= 8 {
		b.ListLevel = gen.NewOptInt(ilvl)
	}
	if acc.images != nil {
		b.Images = acc.images
	}
	if acc.comments != nil {
		b.Comments = acc.comments
	}
	return b
}

func (r *docxReader) table(part string, t *Node) (gen.Block, error) {
	b := gen.Block{Type: gen.BlockTypeTable, Rows: []gen.Row{}}
	if m := t.Path(NsW, "tblPr", "tblPrChange"); m != nil {
		r.rev(RevTable, m, "")
	}
	if m := t.Path(NsW, "tblGrid", "tblGridChange"); m != nil {
		r.rev(RevTable, m, "")
	}
	for _, tr := range rowsOf(t) {
		trPr := tr.Child(NsW, "trPr")
		if m := trPr.Child(NsW, "del"); m != nil {
			r.rev(RevRowDelete, m, deletedText(tr))
			continue
		}
		if m := trPr.Child(NsW, "ins"); m != nil {
			r.rev(RevRowInsert, m, "")
		}
		if m := trPr.Child(NsW, "trPrChange"); m != nil {
			r.rev(RevTable, m, "")
		}
		row := gen.Row{Cells: []gen.Cell{}}
		for _, tc := range cellsOf(tr) {
			tcPr := tc.Child(NsW, "tcPr")
			if m := tcPr.Child(NsW, "cellDel"); m != nil {
				r.rev(RevCellDelete, m, deletedText(tc))
				continue
			}
			if m := tcPr.Child(NsW, "cellIns"); m != nil {
				r.rev(RevCellInsert, m, "")
			}
			for _, k := range []string{"tcPrChange", "cellMerge"} {
				if m := tcPr.Child(NsW, k); m != nil {
					r.rev(RevTable, m, "")
				}
			}
			cell := gen.Cell{ColSpan: 1, Blocks: []gen.Block{}}
			if v, ok := tcPr.Val(NsW, "gridSpan"); ok {
				if n, err := strconv.Atoi(v); err == nil && n > 1 {
					cell.ColSpan = n
				}
			}
			if v, ok := tcPr.Val(NsW, "vMerge"); ok && v != "restart" {
				cell.Merged = gen.NewOptBool(true)
				row.Cells = append(row.Cells, cell)
				continue
			}
			blocks, err := r.blocks(part, tc)
			if err != nil {
				return b, err
			}
			cell.Blocks = blocks
			row.Cells = append(row.Cells, cell)
		}
		b.Rows = append(b.Rows, row)
	}
	return b, nil
}

func rowsOf(t *Node) []*Node { return through(t, "tr") }

func cellsOf(tr *Node) []*Node { return through(tr, "tc") }

func through(n *Node, local string) []*Node {
	var out []*Node
	for _, c := range n.Children {
		switch {
		case c.Is(NsW, local):
			out = append(out, c)
		case c.Is(NsW, "sdt"):
			out = append(out, through(c.Child(NsW, "sdtContent"), local)...)
		case c.Is(NsW, "customXml"):
			out = append(out, through(c, local)...)
		}
	}
	return out
}

func deletedText(n *Node) string {
	var b strings.Builder
	n.Walk(func(c *Node) bool {
		if c.Is(NsW, "delText") || c.Is(NsW, "t") {
			b.WriteString(c.AllText())
			return false
		}
		return true
	})
	return b.String()
}

func (r *docxReader) rev(kind gen.RevisionKind, m *Node, text string) {
	rv := gen.Revision{Kind: kind, Text: text}
	rv.ID = optStr(m.Attr(NsW, "id"))
	rv.Author = optStr(m.Attr(NsW, "author"))
	rv.Date = optStr(m.Attr(NsW, "date"))
	r.revs = append(r.revs, rv)
}

func (r *docxReader) write(acc *paraAcc, s string) {
	acc.text.WriteString(s)
	for _, id := range r.open {
		_, _ = r.anchors[id].WriteString(s)
	}
}

func (r *docxReader) paragraphEnd() {
	for _, id := range r.open {
		_, _ = r.anchors[id].WriteString("\n")
	}
}

func (r *docxReader) commentRange(c *Node, acc *paraAcc) {
	id := c.Attr(NsW, "id")
	if c.Local == "commentRangeStart" {
		if _, ok := r.anchors[id]; !ok {
			r.anchors[id] = &strings.Builder{}
			r.open = append(r.open, id)
		}
		if acc != nil && !slices.Contains(acc.comments, id) {
			acc.comments = append(acc.comments, id)
		}
		return
	}
	r.open = slices.DeleteFunc(r.open, func(o string) bool { return o == id })
}

func (r *docxReader) inline(part string, n *Node, acc *paraAcc, deleted bool) error {
	for _, c := range n.Children {
		if c.Kind != ElemNode {
			continue
		}
		switch {
		case c.Space == NsMath && (c.Local == "oMath" || c.Local == "oMathPara"):
			var b strings.Builder
			for _, t := range c.Find(NsMath, "t") {
				b.WriteString(t.AllText())
			}
			r.write(acc, b.String())
		case c.Space != NsW && c.Local == "AlternateContent" && c.Space == NsMC:
			if ch := c.Child(NsMC, "Choice"); ch != nil {
				if err := r.inline(part, ch, acc, deleted); err != nil {
					return err
				}
			}
		case c.Space != NsW:
		case c.Local == "r":
			if err := r.run(part, c, acc); err != nil {
				return err
			}
		case c.Local == "ins", c.Local == "moveTo":
			mark := acc.text.Len()
			if err := r.inline(part, c, acc, deleted); err != nil {
				return err
			}
			kind := RevInsert
			if c.Local == "moveTo" {
				kind = RevMoveTo
			}
			r.rev(kind, c, acc.text.String()[mark:])
		case c.Local == "del", c.Local == "moveFrom":
			kind := RevDelete
			if c.Local == "moveFrom" {
				kind = RevMoveFrom
			}
			r.rev(kind, c, deletedText(c))
		case c.Local == "hyperlink", c.Local == "smartTag", c.Local == "customXml", c.Local == "fldSimple",
			c.Local == "dir", c.Local == "bdo":
			if err := r.inline(part, c, acc, deleted); err != nil {
				return err
			}
		case c.Local == "sdt":
			if err := r.inline(part, c.Child(NsW, "sdtContent"), acc, deleted); err != nil {
				return err
			}
		case c.Local == "commentRangeStart", c.Local == "commentRangeEnd":
			r.commentRange(c, acc)
		}
	}
	return nil
}

func (r *docxReader) run(part string, run *Node, acc *paraAcc) error {
	mark := acc.text.Len()
	var change *Node
	for _, c := range run.Elems() {
		if c.Space == NsMC && c.Local == "AlternateContent" {
			if ch := c.Child(NsMC, "Choice"); ch != nil {
				if err := r.runObjects(part, ch, acc); err != nil {
					return err
				}
			}
			continue
		}
		if c.Space != NsW {
			continue
		}
		switch c.Local {
		case "t":
			r.write(acc, c.AllText())
		case "tab", "ptab":
			r.write(acc, "\t")
		case "br", "cr":
			r.write(acc, "\n")
		case "noBreakHyphen":
			r.write(acc, "-")
		case "rPr":
			change = c.Child(NsW, "rPrChange")
		case "commentReference":
			if id := c.Attr(NsW, "id"); !slices.Contains(acc.comments, id) {
				acc.comments = append(acc.comments, id)
			}
		case "drawing", "pict", "object":
			if err := r.runObjects(part, c, acc); err != nil {
				return err
			}
		}
	}
	if change != nil {
		r.rev(RevFormat, change, acc.text.String()[mark:])
	}
	return nil
}

func (r *docxReader) runObjects(part string, n *Node, acc *paraAcc) error {
	var err error
	n.Walk(func(c *Node) bool {
		if err != nil {
			return false
		}
		switch {
		case c.Is(NsA, "blip"):
			name, descr := "", ""
			for p := c.Parent; p != nil && p != n.Parent; p = p.Parent {
				if d := p.Child(NsWP, "docPr"); d != nil {
					name, descr = d.Attr("", "name"), d.Attr("", "descr")
					break
				}
			}
			id := c.Attr(NsR, "embed")
			if id == "" {
				id = c.Attr(NsR, "link")
			}
			err = r.imageRef(part, id, name, descr, acc)
		case c.Is(NsV, "imagedata"):
			id := c.Attr(NsR, "id")
			if id == "" {
				id = c.Attr(NsO, "relid")
			}
			err = r.imageRef(part, id, c.Parent.Attr("", "id"), c.Attr(NsO, "title"), acc)
		case c.Is(NsW, "txbxContent"):
			var blocks []gen.Block
			blocks, err = r.blocks(part, c)
			acc.extra = append(acc.extra, blocks...)
			return false
		}
		return true
	})
	return err
}

func (r *docxReader) imageRef(part, id, name, descr string, acc *paraAcc) error {
	rels, err := r.relsOf(part)
	if err != nil {
		return err
	}
	rel, ok := rels[id]
	if !ok {
		return nil
	}
	ref := gen.ImageRef{Name: optStr(name), Description: optStr(descr)}
	if !rel.External && r.p.Has(rel.Part) {
		ref.Part = rel.Part
		if err := r.image(rel.Part); err != nil {
			return err
		}
	}
	acc.images = append(acc.images, ref)
	return nil
}

func (r *docxReader) image(part string) error {
	img, err := imageOf(r.p, part, r.withData, r.seen)
	if err == nil && img != nil {
		r.images = append(r.images, *img)
	}
	return err
}

func imageOf(p *Package, part string, withData bool, seen map[string]bool) (*gen.Image, error) {
	if seen[part] {
		return nil, nil
	}
	seen[part] = true
	b, err := p.Read(part)
	if err != nil {
		return nil, err
	}
	sum := sha256.Sum256(b)
	img := &gen.Image{Part: part, ContentType: p.ContentType(part), Size: int64(len(b)), SHA256: hex.EncodeToString(sum[:])}
	if withData {
		img.Data = gen.NewOptString(base64.StdEncoding.EncodeToString(b))
	}
	return img, nil
}
