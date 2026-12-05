package ops

import (
	"strconv"
	"strings"

	"github.com/ZhijieGears/office/gen"
)

func ReadPptx(data []byte, l Limits, images bool) gen.PptxResult {
	res, err := readPptx(data, l, images)
	if err != nil {
		return gen.PptxResult{Valid: false, Problems: []gen.FileProblem{ProblemOf(err)}}
	}
	return res
}

type pptxReader struct {
	p        *Package
	withData bool
	seen     map[string]bool
	images   []gen.Image
}

func readPptx(data []byte, l Limits, withData bool) (gen.PptxResult, error) {
	p, main, err := OpenKind(data, l, KindPowerPoint)
	if err != nil {
		return gen.PptxResult{}, err
	}
	r := &pptxReader{p: p, withData: withData, seen: map[string]bool{}}
	doc, err := parsePart(p, main)
	if err != nil {
		return gen.PptxResult{}, err
	}
	rels, err := relMap(p, main)
	if err != nil {
		return gen.PptxResult{}, err
	}
	res := gen.PptxResult{Valid: true, Problems: []gen.FileProblem{}, Slides: []gen.Slide{}}
	for i, id := range doc.Root().Path(NsP, "sldIdLst").Elems() {
		rel, ok := rels[id.Attr(NsR, "id")]
		if !ok || rel.External || !p.Has(rel.Part) {
			return res, fileErr(ProblemMalformed, "slide %d has no part", i+1)
		}
		s, err := r.slide(rel.Part, i+1)
		if err != nil {
			return res, err
		}
		res.Slides = append(res.Slides, s)
	}
	res.Images = r.images
	if res.Images == nil {
		res.Images = []gen.Image{}
	}
	return res, nil
}

func parsePart(p *Package, part string) (*Node, error) {
	b, err := p.Read(part)
	if err != nil {
		return nil, err
	}
	return ParseXML(b)
}

func relMap(p *Package, part string) (map[string]Rel, error) {
	rels, err := p.Rels(part)
	if err != nil {
		return nil, err
	}
	m := make(map[string]Rel, len(rels))
	for _, r := range rels {
		m[r.ID] = r
	}
	return m, nil
}

func (r *pptxReader) slide(part string, number int) (gen.Slide, error) {
	s := gen.Slide{Number: number, Shapes: []gen.Shape{}, Notes: []string{}}
	doc, err := parsePart(r.p, part)
	if err != nil {
		return s, err
	}
	root := doc.Root()
	if v := root.Attr("", "show"); v == "0" || v == "false" {
		s.Hidden = true
	}
	rels, err := relMap(r.p, part)
	if err != nil {
		return s, err
	}
	for _, rel := range rels {
		if rel.External || !r.p.Has(rel.Part) {
			continue
		}
		switch rel.Kind {
		case "slideLayout":
			if l, err := parsePart(r.p, rel.Part); err == nil {
				s.Layout = optStr(l.Root().Child(NsP, "cSld").Attr("", "name"))
			} else {
				return s, err
			}
		case "notesSlide":
			n, err := parsePart(r.p, rel.Part)
			if err != nil {
				return s, err
			}
			for _, sp := range n.Root().Find(NsP, "sp") {
				if ph := sp.Path(NsP, "nvSpPr", "nvPr", "ph"); ph != nil && ph.Attr("", "type") == "body" {
					for _, para := range paragraphsOf(sp.Child(NsP, "txBody")) {
						s.Notes = append(s.Notes, para.Text)
					}
				}
			}
		}
	}
	if err := r.shapes(root.Path(NsP, "cSld", "spTree"), rels, &s); err != nil {
		return s, err
	}
	return s, nil
}

func (r *pptxReader) shapes(tree *Node, rels map[string]Rel, s *gen.Slide) error {
	if tree == nil {
		return nil
	}
	for _, c := range tree.Elems() {
		switch {
		case c.Is(NsMC, "AlternateContent"):
			if ch := c.Child(NsMC, "Choice"); ch != nil {
				if err := r.shapes(ch, rels, s); err != nil {
					return err
				}
			}
		case c.Is(NsP, "grpSp"):
			if err := r.shapes(c, rels, s); err != nil {
				return err
			}
		case c.Is(NsP, "sp"):
			sh := gen.Shape{Name: c.Path(NsP, "nvSpPr", "cNvPr").Attr("", "name")}
			if ph := c.Path(NsP, "nvSpPr", "nvPr", "ph"); ph != nil {
				t := ph.Attr("", "type")
				if t == "" {
					t = "obj"
				}
				sh.Placeholder = gen.NewOptString(t)
			}
			if tb := c.Child(NsP, "txBody"); tb != nil {
				sh.Paragraphs = paragraphsOf(tb)
			}
			if t := sh.Placeholder.Value; (t == "title" || t == "ctrTitle") && !s.Title.Set {
				var lines []string
				for _, p := range sh.Paragraphs {
					lines = append(lines, p.Text)
				}
				s.Title = gen.NewOptString(strings.Join(lines, "\n"))
			}
			s.Shapes = append(s.Shapes, sh)
		case c.Is(NsP, "pic"):
			nv := c.Path(NsP, "nvPicPr", "cNvPr")
			sh := gen.Shape{Name: nv.Attr("", "name")}
			ref := gen.ImageRef{Name: optStr(nv.Attr("", "name")), Description: optStr(nv.Attr("", "descr"))}
			if blip := c.Path(NsP, "blipFill").Child(NsA, "blip"); blip != nil {
				id := blip.Attr(NsR, "embed")
				if id == "" {
					id = blip.Attr(NsR, "link")
				}
				if rel, ok := rels[id]; ok && !rel.External && r.p.Has(rel.Part) {
					ref.Part = rel.Part
					img, err := imageOf(r.p, rel.Part, r.withData, r.seen)
					if err != nil {
						return err
					}
					if img != nil {
						r.images = append(r.images, *img)
					}
				}
			}
			sh.Image = gen.NewOptImageRef(ref)
			s.Shapes = append(s.Shapes, sh)
		case c.Is(NsP, "graphicFrame"):
			tbl := c.Path(NsA, "graphic", "graphicData", "tbl")
			if tbl == nil {
				continue
			}
			sh := gen.Shape{Name: c.Path(NsP, "nvGraphicFramePr", "cNvPr").Attr("", "name"), Table: [][]string{}}
			for _, tr := range tbl.Elems() {
				if !tr.Is(NsA, "tr") {
					continue
				}
				row := []string{}
				for _, tc := range tr.Elems() {
					if !tc.Is(NsA, "tc") {
						continue
					}
					var lines []string
					for _, p := range paragraphsOf(tc.Child(NsA, "txBody")) {
						lines = append(lines, p.Text)
					}
					row = append(row, strings.Join(lines, "\n"))
				}
				sh.Table = append(sh.Table, row)
			}
			s.Shapes = append(s.Shapes, sh)
		}
	}
	return nil
}

func paragraphsOf(tb *Node) []gen.TextParagraph {
	out := []gen.TextParagraph{}
	if tb == nil {
		return out
	}
	for _, p := range tb.Elems() {
		if !p.Is(NsA, "p") {
			continue
		}
		var b strings.Builder
		for _, c := range p.Elems() {
			switch {
			case c.Is(NsA, "r"), c.Is(NsA, "fld"):
				b.WriteString(c.Child(NsA, "t").AllText())
			case c.Is(NsA, "br"):
				b.WriteString("\n")
			}
		}
		level := 0
		if v, err := strconv.Atoi(p.Child(NsA, "pPr").Attr("", "lvl")); err == nil && v >= 0 && v <= 8 {
			level = v
		}
		out = append(out, gen.TextParagraph{Text: b.String(), Level: level})
	}
	return out
}
