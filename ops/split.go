package ops

import (
	"encoding/base64"
	"strconv"

	"github.com/ZhijieGears/office/gen"
)

func SplitDocx(data []byte, at string, level int, l Limits) gen.SplitResult {
	files, err := splitDocx(data, at, level, l)
	if err != nil {
		return gen.SplitResult{Valid: false, Problems: []gen.FileProblem{ProblemOf(err)}}
	}
	return gen.SplitResult{Valid: true, Problems: []gen.FileProblem{}, Files: files}
}

type segment struct{ from, to int }

func splitDocx(data []byte, at string, level int, l Limits) ([]string, error) {
	p, main, err := OpenKind(data, l, KindWord)
	if err != nil {
		return nil, err
	}
	doc, err := parsePart(p, main)
	if err != nil {
		return nil, err
	}
	body := doc.Root().Child(NsW, "body")
	if body == nil {
		return nil, fileErr(ProblemMalformed, "no body")
	}
	styles, err := loadWordStyles(p, main)
	if err != nil {
		return nil, err
	}
	kids := body.Children
	var cuts []int
	for i, c := range kids {
		if !c.Is(NsW, "p") {
			continue
		}
		ppr := c.Child(NsW, "pPr")
		switch at {
		case "heading":
			if h := paraHeading(ppr, styles); h > 0 && h <= level {
				cuts = append(cuts, i)
			}
		case "page_break":
			before, after := pageBreaks(c)
			if before || ppr.On(NsW, "pageBreakBefore") {
				cuts = append(cuts, i)
			}
			if after {
				cuts = append(cuts, i+1)
			}
		case "section":
			if ppr.Child(NsW, "sectPr") != nil {
				cuts = append(cuts, i+1)
			}
		}
	}
	var segs []segment
	from := 0
	for _, c := range append(cuts, len(kids)) {
		if c > from && hasBlocks(kids[from:c]) {
			segs = append(segs, segment{from, c})
			from = c
		} else if c > from {
			from = c
		}
	}
	if len(segs) == 0 {
		segs = []segment{{0, len(kids)}}
	}
	var out []string
	for _, s := range segs {
		b, err := buildSegment(data, l, s)
		if err != nil {
			return nil, err
		}
		out = append(out, base64.StdEncoding.EncodeToString(b))
	}
	return out, nil
}

func hasBlocks(nodes []*Node) bool {
	found := false
	for _, n := range nodes {
		n.Walk(func(c *Node) bool {
			switch {
			case found, c.Is(NsW, "pPr"), c.Is(NsW, "sectPr"):
				return false
			case c.Is(NsW, "tbl"), c.Is(NsW, "drawing"), c.Is(NsW, "pict"), c.Is(NsW, "object"):
				found = true
			case c.Is(NsW, "t") && c.AllText() != "":
				found = true
			}
			return !found
		})
	}
	return found
}

func paraHeading(ppr *Node, styles wordStyles) int {
	if v, ok := ppr.Val(NsW, "outlineLvl"); ok {
		if n, err := strconv.Atoi(v); err == nil && n <= 8 {
			return n + 1
		}
		return 0
	}
	style, _ := ppr.Val(NsW, "pStyle")
	if style == "" {
		style = styles.defaultParaS
	}
	return styles.heading(style)
}

func pageBreaks(p *Node) (before, after bool) {
	text := false
	p.Walk(func(c *Node) bool {
		switch {
		case c.Is(NsW, "del"), c.Is(NsW, "moveFrom"), c.Is(NsW, "pPr"):
			return false
		case c.Is(NsW, "t"):
			if c.AllText() != "" {
				text = true
			}
		case c.Is(NsW, "br") && c.Attr(NsW, "type") == "page":
			if text {
				after = true
			} else {
				before = true
			}
		}
		return true
	})
	return before, after
}

func buildSegment(data []byte, l Limits, s segment) ([]byte, error) {
	p, main, err := OpenKind(data, l, KindWord)
	if err != nil {
		return nil, err
	}
	d := newWordDoc(p, main)
	doc, err := d.tree(main)
	if err != nil {
		return nil, err
	}
	body := doc.Root().Child(NsW, "body")
	kids := body.Children
	final := body.Child(NsW, "sectPr")
	for i := max(s.to-1, 0); i < len(kids); i++ {
		if sp := kids[i].Path(NsW, "pPr", "sectPr"); kids[i].Is(NsW, "p") && sp != nil {
			final = sp
			break
		}
	}
	var keep []*Node
	for _, k := range kids[s.from:s.to] {
		if !k.Is(NsW, "sectPr") {
			keep = append(keep, k)
		}
	}
	if final != nil {
		final.Remove()
	}
	body.Children = nil
	body.dirty = true
	body.Append(keep...)
	if final != nil {
		body.Append(final)
	}
	if err := pruneWord(d); err != nil {
		return nil, err
	}
	d.flush()
	if err := p.Prune(); err != nil {
		return nil, err
	}
	return p.Save()
}

func pruneWord(d *wordDoc) error {
	doc, err := d.tree(d.main)
	if err != nil {
		return err
	}
	refs := map[string]map[string]bool{"footnotes": {}, "endnotes": {}, "comments": {}}
	usedRel := map[string]bool{}
	relAttrs(doc, func(el *Node, i int) { usedRel[el.Attrs[i].Value] = true })
	doc.Walk(func(c *Node) bool {
		switch {
		case c.Is(NsW, "footnoteReference"):
			refs["footnotes"][c.Attr(NsW, "id")] = true
		case c.Is(NsW, "endnoteReference"):
			refs["endnotes"][c.Attr(NsW, "id")] = true
		case c.Is(NsW, "commentReference"), c.Is(NsW, "commentRangeStart"):
			refs["comments"][c.Attr(NsW, "id")] = true
		}
		return true
	})
	for kind, used := range refs {
		part, err := d.story(kind)
		if err != nil {
			return err
		}
		if part == "" {
			continue
		}
		t, err := d.tree(part)
		if err != nil {
			return err
		}
		for _, n := range t.Root().Elems() {
			if t := n.Attr(NsW, "type"); t != "" && t != "normal" {
				continue
			}
			if !used[n.Attr(NsW, "id")] {
				n.Remove()
			}
		}
	}
	rels, err := d.relsOf(d.main)
	if err != nil {
		return err
	}
	var kept []Rel
	for _, r := range rels {
		switch r.Kind {
		case "image", "hyperlink", "oleObject", "package", "chart", "diagramData", "diagramLayout", "diagramQuickStyle",
			"diagramColors", "control", "video", "audio", "media", "subDocument", "frame":
			if !usedRel[r.ID] {
				continue
			}
		}
		kept = append(kept, r)
	}
	d.rels[d.main] = kept
	return nil
}
