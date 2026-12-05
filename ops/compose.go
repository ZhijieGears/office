package ops

import (
	"encoding/base64"
	"fmt"
	"strconv"
	"strings"

	"github.com/ZhijieGears/office/gen"
)

const NsW14 = "http://schemas.microsoft.com/office/word/2010/wordml"

type ComposePart struct {
	File   []byte
	Marker string
	Break  string
}

func ComposeDocx(base []byte, parts []ComposePart, l Limits) gen.ComposeResult {
	fail := func(i int, err error) gen.ComposeResult {
		return gen.ComposeResult{Valid: false, Problems: []gen.InputProblem{{File: i, Problem: ProblemOf(err)}}}
	}
	p, main, err := OpenKind(base, l, KindWord)
	if err != nil {
		return fail(0, err)
	}
	d := newWordDoc(p, main)
	for i, part := range parts {
		src, srcMain, err := OpenKind(part.File, l, KindWord)
		if err != nil {
			return fail(i+1, err)
		}
		if err := d.compose(src, srcMain, part); err != nil {
			return fail(i+1, err)
		}
	}
	d.flush()
	out, err := p.Save()
	if err != nil {
		return fail(0, err)
	}
	return gen.ComposeResult{Valid: true, Problems: []gen.InputProblem{}, File: gen.NewOptString(base64.StdEncoding.EncodeToString(out))}
}

type importer struct {
	d       *wordDoc
	src     *wordDoc
	memo    map[string]string
	rel     map[string]map[string]string
	styles  map[string]bool
	nums    map[string]string
	notes   map[string]map[string]string
	nextBkm int
	nextDoc int
	bkNames map[string]bool
}

func (d *wordDoc) compose(src *Package, srcMain string, part ComposePart) error {
	doc, err := d.tree(d.main)
	if err != nil {
		return err
	}
	body := doc.Root().Child(NsW, "body")
	s := newWordDoc(src, srcMain)
	sdoc, err := s.tree(srcMain)
	if err != nil {
		return err
	}
	sbody := sdoc.Root().Child(NsW, "body")
	if body == nil || sbody == nil {
		return fileErr(ProblemMalformed, "no body")
	}
	var content []*Node
	var srcSect *Node
	for _, c := range sbody.Children {
		if c.Is(NsW, "sectPr") {
			srcSect = c
			continue
		}
		if c.Kind == ElemNode {
			content = append(content, c.Clone())
		}
	}
	im := &importer{
		d: d, src: s, memo: map[string]string{}, rel: map[string]map[string]string{}, styles: map[string]bool{},
		nums: map[string]string{}, notes: map[string]map[string]string{}, bkNames: map[string]bool{},
	}
	im.scanTarget(doc.Root())
	for _, c := range content {
		if err := im.importTree(c, srcMain, d.main); err != nil {
			return err
		}
	}
	declarePrefixes(doc.Root(), sdoc.Root(), content)
	for _, c := range content {
		dropHeaderRefs(c)
	}
	if part.Marker != "" {
		target := findMarker(body, part.Marker)
		if target == nil {
			return fileErr(ProblemMarker, "no paragraph %q", part.Marker)
		}
		parent, at := target.Parent, target.Index()
		target.Remove()
		parent.Insert(at, content...)
		if parent.Is(NsW, "tc") && !lastIsParagraph(parent) {
			parent.Append(emptyParagraph(body))
		}
		return nil
	}
	sect := body.Child(NsW, "sectPr")
	at := len(body.Children)
	if sect != nil {
		at = sect.Index()
	}
	switch part.Break {
	case "", "page":
		content = append([]*Node{pageBreak(body)}, content...)
	case "section":
		if sect != nil && srcSect != nil {
			brk := emptyParagraph(body)
			ppr := NewElem(body.Prefix, "pPr", NsW)
			ppr.Append(sect.Clone())
			brk.Append(ppr)
			content = append([]*Node{brk}, content...)
			ns := srcSect.Clone()
			declarePrefixes(doc.Root(), sdoc.Root(), []*Node{ns})
			dropHeaderRefs(ns)
			if err := im.importTree(ns, srcMain, d.main); err != nil {
				return err
			}
			body.Insert(at, content...)
			sect.Remove()
			body.Append(ns)
			return nil
		}
	}
	body.Insert(at, content...)
	return nil
}

func lastIsParagraph(n *Node) bool {
	els := n.Elems()
	return len(els) > 0 && els[len(els)-1].Is(NsW, "p")
}

func emptyParagraph(like *Node) *Node { return NewElem(like.Prefix, "p", NsW) }

func pageBreak(like *Node) *Node {
	p := emptyParagraph(like)
	r := NewElem(like.Prefix, "r", NsW)
	r.Append(NewElem(like.Prefix, "br", NsW, Attr{Prefix: like.Prefix, Local: "type", Space: NsW, Value: "page"}))
	p.Append(r)
	return p
}

func findMarker(body *Node, marker string) *Node {
	var found *Node
	body.Walk(func(c *Node) bool {
		if found != nil {
			return false
		}
		if c.Is(NsW, "p") {
			if paraText(c) == marker {
				found = c
			}
			return false
		}
		return true
	})
	return found
}

// dropHeaderRefs removes header and footer references from section properties brought in: the result keeps
// the target's headers and footers, which a section without references inherits from the one before
// (ISO/IEC 29500-1 17.10.5).
func dropHeaderRefs(n *Node) {
	for _, s := range n.Find(NsW, "sectPr") {
		for _, c := range s.Elems() {
			if c.Is(NsW, "headerReference") || c.Is(NsW, "footerReference") {
				c.Remove()
			}
		}
	}
}

func declarePrefixes(root, srcRoot *Node, content []*Node) {
	have := map[string]bool{}
	for _, a := range root.Attrs {
		if a.Prefix == "xmlns" {
			have[a.Local] = true
		}
	}
	srcDecl := map[string]string{}
	for _, a := range srcRoot.Attrs {
		if a.Prefix == "xmlns" {
			srcDecl[a.Local] = a.Value
		}
	}
	var added []string
	use := func(prefix string) {
		if prefix == "" || prefix == "xmlns" || prefix == "xml" || have[prefix] {
			return
		}
		if uri, ok := srcDecl[prefix]; ok {
			root.Attrs = append(root.Attrs, Attr{Prefix: "xmlns", Local: prefix, Value: uri})
			root.dirty = true
			have[prefix] = true
			added = append(added, prefix)
		}
	}
	for _, c := range content {
		c.Walk(func(n *Node) bool {
			if n.Kind == ElemNode {
				use(n.Prefix)
				for _, a := range n.Attrs {
					use(a.Prefix)
				}
			}
			return true
		})
	}
	ign := strings.Fields(srcRoot.Attr(NsMC, "Ignorable"))
	cur := root.Attr(NsMC, "Ignorable")
	for _, p := range added {
		if contains(ign, p) && !contains(strings.Fields(cur), p) {
			cur = strings.TrimSpace(cur + " " + p)
		}
	}
	if cur != root.Attr(NsMC, "Ignorable") {
		mc := ""
		for _, a := range root.Attrs {
			if a.Prefix == "xmlns" && a.Value == NsMC {
				mc = a.Local
			}
		}
		if mc != "" {
			root.SetAttr(mc, "Ignorable", NsMC, cur)
		}
	}
}

func (im *importer) scanTarget(root *Node) {
	root.Walk(func(n *Node) bool {
		switch {
		case n.Is(NsW, "bookmarkStart"):
			if id, err := strconv.Atoi(n.Attr(NsW, "id")); err == nil && id >= im.nextBkm {
				im.nextBkm = id + 1
			}
			im.bkNames[n.Attr(NsW, "name")] = true
		case n.Is(NsWP, "docPr"):
			if id, err := strconv.Atoi(n.Attr("", "id")); err == nil && id >= im.nextDoc {
				im.nextDoc = id + 1
			}
		}
		return true
	})
}

func (im *importer) importTree(n *Node, srcPart, dstPart string) error {
	var err error
	relAttrs(n, func(el *Node, i int) {
		if err != nil {
			return
		}
		var id string
		id, err = im.relID(srcPart, dstPart, el.Attrs[i].Value)
		if err == nil && id != el.Attrs[i].Value {
			el.Attrs[i].Value = id
			el.dirty = true
		}
	})
	if err != nil {
		return err
	}
	bkm := map[string]string{}
	var visit func(c *Node) error
	visit = func(c *Node) error {
		if c.Kind != ElemNode {
			return nil
		}
		if c.RemoveAttrs(func(a Attr) bool { return a.Space == NsW14 && (a.Local == "paraId" || a.Local == "textId") }) > 0 {
			c.dirty = true
		}
		switch {
		case c.Is(NsW, "pStyle"), c.Is(NsW, "rStyle"), c.Is(NsW, "tblStyle"):
			if err := im.style(wordVal(c)); err != nil {
				return err
			}
		case c.Is(NsW, "numId") && c.Parent.Is(NsW, "numPr"):
			id, err := im.num(wordVal(c))
			if err != nil {
				return err
			}
			if id != wordVal(c) {
				setWordVal(c, id)
			}
		case c.Is(NsW, "bookmarkStart"), c.Is(NsW, "bookmarkEnd"):
			old := c.Attr(NsW, "id")
			id, ok := bkm[old]
			if !ok {
				id = strconv.Itoa(im.nextBkm)
				im.nextBkm++
				bkm[old] = id
			}
			c.SetAttr(c.Prefix, "id", NsW, id)
			if name := c.Attr(NsW, "name"); c.Local == "bookmarkStart" && name != "" {
				for im.bkNames[name] {
					name += "_1"
				}
				im.bkNames[name] = true
				c.SetAttr(c.Prefix, "name", NsW, name)
			}
		case c.Is(NsWP, "docPr"):
			c.SetAttr("", "id", "", strconv.Itoa(im.nextDoc))
			im.nextDoc++
		case c.Is(NsW, "footnoteReference"):
			return im.note(c, "footnotes", "footnote")
		case c.Is(NsW, "endnoteReference"):
			return im.note(c, "endnotes", "endnote")
		case c.Is(NsW, "commentRangeStart"), c.Is(NsW, "commentRangeEnd"), c.Is(NsW, "commentReference"):
			return im.note(c, "comments", "comment")
		}
		for _, k := range c.Children {
			if err := visit(k); err != nil {
				return err
			}
		}
		return nil
	}
	return visit(n)
}

func (im *importer) relID(srcPart, dstPart, id string) (string, error) {
	m := im.rel[srcPart]
	if m == nil {
		m = map[string]string{}
		im.rel[srcPart] = m
	}
	if n, ok := m[id]; ok {
		return n, nil
	}
	rels, err := im.src.relsOf(srcPart)
	if err != nil {
		return "", err
	}
	for _, r := range rels {
		if r.ID != id {
			continue
		}
		target := r.Target
		if !r.External {
			if !im.src.p.Has(r.Part) {
				return id, nil
			}
			name, err := copyPart(im.src.p, r.Part, im.d.p, im.memo)
			if err != nil {
				return "", err
			}
			target = relTarget(dstPart, name)
		}
		n, err := im.d.addRel(dstPart, r.Type, target, r.External)
		if err != nil {
			return "", err
		}
		m[id] = n
		return n, nil
	}
	return id, nil
}

// A style brings the styles it names in w:basedOn, w:next and w:link (ECMA-376 Part 1, 17.7.4 Style Definitions).
func (im *importer) style(id string) error {
	if id == "" || im.styles[id] {
		return nil
	}
	im.styles[id] = true
	srcPart, err := im.src.story("styles")
	if err != nil || srcPart == "" {
		return err
	}
	stree, err := im.src.tree(srcPart)
	if err != nil {
		return err
	}
	var def *Node
	for _, s := range stree.Root().Elems() {
		if s.Is(NsW, "style") && s.Attr(NsW, "styleId") == id {
			def = s
		}
	}
	if def == nil {
		return nil
	}
	_, ttree, err := im.d.ensureStory("styles")
	if err != nil {
		return err
	}
	for _, s := range ttree.Root().Elems() {
		if s.Is(NsW, "style") && s.Attr(NsW, "styleId") == id {
			return nil
		}
	}
	c := def.Clone()
	declarePrefixes(ttree.Root(), stree.Root(), []*Node{c})
	ttree.Root().Append(c)
	for _, k := range []string{"basedOn", "next", "link"} {
		if v, ok := c.Val(NsW, k); ok {
			if err := im.style(v); err != nil {
				return err
			}
		}
	}
	if np := c.Path(NsW, "pPr", "numPr"); np != nil {
		if n := np.Child(NsW, "numId"); n != nil {
			id, err := im.num(wordVal(n))
			if err != nil {
				return err
			}
			setWordVal(n, id)
		}
	}
	return nil
}

func (im *importer) num(id string) (string, error) {
	if id == "" || id == "0" {
		return id, nil
	}
	if n, ok := im.nums[id]; ok {
		return n, nil
	}
	srcPart, err := im.src.story("numbering")
	if err != nil || srcPart == "" {
		return id, err
	}
	stree, err := im.src.tree(srcPart)
	if err != nil {
		return "", err
	}
	var num, abs *Node
	for _, n := range stree.Root().Elems() {
		if n.Is(NsW, "num") && n.Attr(NsW, "numId") == id {
			num = n
		}
	}
	if num == nil {
		return id, nil
	}
	absID, _ := num.Val(NsW, "abstractNumId")
	for _, n := range stree.Root().Elems() {
		if n.Is(NsW, "abstractNum") && n.Attr(NsW, "abstractNumId") == absID {
			abs = n
		}
	}
	_, ttree, err := im.d.ensureStory("numbering")
	if err != nil {
		return "", err
	}
	root := ttree.Root()
	maxNum, maxAbs, lastAbs := 0, -1, -1
	for i, n := range root.Children {
		switch {
		case n.Is(NsW, "num"):
			if v, err := strconv.Atoi(n.Attr(NsW, "numId")); err == nil && v > maxNum {
				maxNum = v
			}
		case n.Is(NsW, "abstractNum"):
			if v, err := strconv.Atoi(n.Attr(NsW, "abstractNumId")); err == nil && v > maxAbs {
				maxAbs = v
			}
			lastAbs = i
		}
	}
	newNum := strconv.Itoa(maxNum + 1)
	im.nums[id] = newNum
	nc := num.Clone()
	nc.SetAttr(nc.Prefix, "numId", NsW, newNum)
	if abs != nil {
		ac := abs.Clone()
		newAbs := strconv.Itoa(maxAbs + 1)
		ac.SetAttr(ac.Prefix, "abstractNumId", NsW, newAbs)
		if n := ac.Child(NsW, "nsid"); n != nil {
			setWordVal(n, fmt.Sprintf("%08X", 0x4F460000+maxAbs+1))
		}
		declarePrefixes(root, stree.Root(), []*Node{ac, nc})
		root.Insert(lastAbs+1, ac)
		if n := nc.Child(NsW, "abstractNumId"); n != nil {
			setWordVal(n, newAbs)
		}
	}
	at := len(root.Children)
	for i, n := range root.Children {
		if n.Is(NsW, "numIdMacAtCleanup") {
			at = i
		}
	}
	root.Insert(at, nc)
	return newNum, nil
}

func (im *importer) note(ref *Node, kind, elem string) error {
	old := ref.Attr(NsW, "id")
	m := im.notes[kind]
	if m == nil {
		m = map[string]string{}
		im.notes[kind] = m
	}
	if n, ok := m[old]; ok {
		ref.SetAttr(ref.Prefix, "id", NsW, n)
		return nil
	}
	srcPart, err := im.src.story(kind)
	if err != nil || srcPart == "" {
		return err
	}
	stree, err := im.src.tree(srcPart)
	if err != nil {
		return err
	}
	var def *Node
	for _, n := range stree.Root().Elems() {
		if n.Is(NsW, elem) && n.Attr(NsW, "id") == old {
			def = n
		}
	}
	if def == nil {
		return nil
	}
	dstPart, ttree, err := im.d.ensureStory(kind)
	if err != nil {
		return err
	}
	root := ttree.Root()
	next := 1
	for _, n := range root.Elems() {
		if v, err := strconv.Atoi(n.Attr(NsW, "id")); err == nil && v >= next {
			next = v + 1
		}
	}
	if kind != "comments" && len(root.Elems()) == 0 {
		for _, n := range stree.Root().Elems() {
			if t := n.Attr(NsW, "type"); t != "" && t != "normal" {
				c := n.Clone()
				declarePrefixes(root, stree.Root(), []*Node{c})
				root.Append(c)
			}
		}
	}
	id := strconv.Itoa(next)
	m[old] = id
	c := def.Clone()
	c.SetAttr(c.Prefix, "id", NsW, id)
	if err := im.importTree(c, srcPart, dstPart); err != nil {
		return err
	}
	declarePrefixes(root, stree.Root(), []*Node{c})
	root.Append(c)
	ref.SetAttr(ref.Prefix, "id", NsW, id)
	return nil
}
