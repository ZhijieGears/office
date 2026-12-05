package ops

import (
	"path"
	"strconv"
	"strings"
)

const (
	relBase = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/"
	ctWord  = "application/vnd.openxmlformats-officedocument.wordprocessingml."
)

type storyPart struct {
	kind, name, ct, root string
}

func storyParts() []storyPart {
	return []storyPart{
		{"styles", "/word/styles.xml", ctWord + "styles+xml", "styles"},
		{"numbering", "/word/numbering.xml", ctWord + "numbering+xml", "numbering"},
		{"footnotes", "/word/footnotes.xml", ctWord + "footnotes+xml", "footnotes"},
		{"endnotes", "/word/endnotes.xml", ctWord + "endnotes+xml", "endnotes"},
		{"comments", "/word/comments.xml", ctWord + "comments+xml", "comments"},
	}
}

type wordDoc struct {
	p     *Package
	main  string
	trees map[string]*Node
	rels  map[string][]Rel
}

func newWordDoc(p *Package, main string) *wordDoc {
	return &wordDoc{p: p, main: main, trees: map[string]*Node{}, rels: map[string][]Rel{}}
}

func (d *wordDoc) tree(part string) (*Node, error) {
	if t, ok := d.trees[part]; ok {
		return t, nil
	}
	t, err := parsePart(d.p, part)
	if err != nil {
		return nil, err
	}
	d.trees[part] = t
	return t, nil
}

func (d *wordDoc) relsOf(part string) ([]Rel, error) {
	if r, ok := d.rels[part]; ok {
		return r, nil
	}
	r, err := d.p.Rels(part)
	if err != nil {
		return nil, err
	}
	d.rels[part] = r
	return r, nil
}

func (d *wordDoc) story(kind string) (string, error) {
	rels, err := d.relsOf(d.main)
	if err != nil {
		return "", err
	}
	for _, r := range rels {
		if r.Kind == kind && !r.External && d.p.Has(r.Part) {
			return r.Part, nil
		}
	}
	return "", nil
}

func (d *wordDoc) ensureStory(kind string) (string, *Node, error) {
	part, err := d.story(kind)
	if err != nil {
		return "", nil, err
	}
	if part != "" {
		t, err := d.tree(part)
		return part, t, err
	}
	for _, s := range storyParts() {
		if s.kind != kind {
			continue
		}
		name := uniquePart(d.p, s.name)
		t, err := ParseXML([]byte(`<?xml version="1.0" encoding="UTF-8" standalone="yes"?>` + "\n" +
			`<w:` + s.root + ` xmlns:w="` + NsW + `" xmlns:r="` + NsR + `"></w:` + s.root + `>`))
		if err != nil {
			return "", nil, err
		}
		d.trees[name] = t
		d.p.Write(name, nil)
		d.p.SetContentType(name, s.ct)
		if _, err := d.addRel(d.main, relBase+kind, relTarget(d.main, name), false); err != nil {
			return "", nil, err
		}
		return name, t, nil
	}
	return "", nil, fileErr(ProblemMalformed, "no %s part", kind)
}

func (d *wordDoc) addRel(source, typ, target string, external bool) (string, error) {
	rels, err := d.relsOf(source)
	if err != nil {
		return "", err
	}
	used := map[string]bool{}
	for _, r := range rels {
		used[r.ID] = true
	}
	id := ""
	for i := len(rels) + 1; ; i++ {
		if id = "rId" + strconv.Itoa(i); !used[id] {
			break
		}
	}
	r := Rel{ID: id, Type: typ, Kind: typ[strings.LastIndexByte(typ, '/')+1:], Target: target, External: external}
	if !external {
		r.Part = resolve(source, target)
	}
	d.rels[source] = append(rels, r)
	return id, nil
}

func (d *wordDoc) flush() {
	for part, t := range d.trees {
		d.p.Write(part, t.Bytes())
	}
	for part, rels := range d.rels {
		d.p.SaveRels(part, rels)
	}
}

func uniquePart(p *Package, want string) string {
	if !p.Has(want) {
		return want
	}
	ext := path.Ext(want)
	stem := strings.TrimSuffix(want, ext)
	for i := 2; ; i++ {
		if n := stem + "_" + strconv.Itoa(i) + ext; !p.Has(n) {
			return n
		}
	}
}

func copyPart(src *Package, part string, dst *Package, memo map[string]string) (string, error) {
	if n, ok := memo[part]; ok {
		return n, nil
	}
	name := uniquePart(dst, part)
	memo[part] = name
	b, err := src.Read(part)
	if err != nil {
		return "", err
	}
	dst.Write(name, b)
	if ct := src.ContentType(part); ct != "" && dst.ContentType(name) != ct {
		dst.SetContentType(name, ct)
	}
	rels, err := src.Rels(part)
	if err != nil {
		return "", err
	}
	if len(rels) == 0 {
		return name, nil
	}
	out := make([]Rel, 0, len(rels))
	for _, r := range rels {
		if !r.External && src.Has(r.Part) {
			t, err := copyPart(src, r.Part, dst, memo)
			if err != nil {
				return "", err
			}
			r.Target, r.Part = relTarget(name, t), t
		}
		out = append(out, r)
	}
	dst.SaveRels(name, out)
	return name, nil
}

func (p *Package) Prune() error {
	reach := map[string]bool{}
	queue := []string{"/"}
	for len(queue) > 0 {
		src := queue[0]
		queue = queue[1:]
		rels, err := p.Rels(src)
		if err != nil {
			return err
		}
		for _, r := range rels {
			key := strings.ToLower(r.Part)
			if r.External || reach[key] || !p.Has(r.Part) {
				continue
			}
			reach[key] = true
			queue = append(queue, r.Part)
		}
	}
	for _, name := range p.Parts() {
		lower := strings.ToLower(name)
		if lower == "/[content_types].xml" || reach[lower] {
			continue
		}
		if strings.HasSuffix(lower, ".rels") {
			src := strings.Replace(strings.TrimSuffix(name, ".rels"), "/_rels/", "/", 1)
			if lower == "/_rels/.rels" || reach[strings.ToLower(src)] {
				continue
			}
		}
		p.Remove(name)
	}
	return nil
}

func relAttrs(n *Node, f func(el *Node, i int)) {
	n.Walk(func(c *Node) bool {
		for i, a := range c.Attrs {
			if a.Space == NsR && a.Prefix != "xmlns" {
				f(c, i)
			}
		}
		return true
	})
}

func paraText(p *Node) string {
	var b strings.Builder
	p.Walk(func(c *Node) bool {
		switch {
		case c.Is(NsW, "del"), c.Is(NsW, "moveFrom"), c.Is(NsW, "pPr"), c.Is(NsW, "rPr"):
			return false
		case c.Is(NsW, "t"):
			b.WriteString(c.AllText())
		case c.Is(NsW, "tab"):
			b.WriteString("\t")
		}
		return true
	})
	return b.String()
}

func wordVal(n *Node) string {
	if v := n.Attr(NsW, "val"); v != "" {
		return v
	}
	return n.Attr("", "val")
}

func setWordVal(n *Node, v string) {
	prefix := n.Prefix
	n.SetAttr(prefix, "val", NsW, v)
}
