package ops

import (
	"cmp"
	"encoding/base64"
	"slices"
	"strconv"
	"strings"

	"github.com/ZhijieGears/office/gen"
)

type cleaner struct {
	*wordDoc
	kind      Kind
	removed   []gen.Removed
	dropRel   map[string]map[string]gen.RemovedKind
	normalize bool
}

func newCleaner(data []byte, l Limits) (*cleaner, error) {
	p, err := OpenPackage(data, l)
	if err != nil {
		return nil, err
	}
	main, kind, err := p.Main()
	if err != nil {
		return nil, err
	}
	if kind == KindOther {
		return nil, fileErr(ProblemKind, "main part %s is %s", main, p.ContentType(main))
	}
	return &cleaner{wordDoc: newWordDoc(p, main), kind: kind, dropRel: map[string]map[string]gen.RemovedKind{}}, nil
}

func (c *cleaner) record(kind gen.RemovedKind, part string, n int) {
	if n == 0 {
		return
	}
	for i, r := range c.removed {
		if r.Kind == kind && r.Part == part {
			c.removed[i].Count += n
			return
		}
	}
	c.removed = append(c.removed, gen.Removed{Kind: kind, Part: part, Count: n})
}

func (c *cleaner) drop(source string, r Rel, kind gen.RemovedKind) {
	if c.forget(source, r, kind) && !r.External && c.p.Has(r.Part) {
		c.record(kind, r.Part, 1)
	}
}

func (c *cleaner) forget(source string, r Rel, kind gen.RemovedKind) bool {
	m := c.dropRel[source]
	if m == nil {
		m = map[string]gen.RemovedKind{}
		c.dropRel[source] = m
	}
	if _, ok := m[r.ID]; ok {
		return false
	}
	m[r.ID] = kind
	return true
}

func (c *cleaner) eachRel(f func(source string, r Rel)) error {
	sources := append([]string{"/"}, c.p.Parts()...)
	for _, s := range sources {
		if strings.HasSuffix(strings.ToLower(s), ".rels") {
			continue
		}
		rels, err := c.relsOf(s)
		if err != nil {
			return err
		}
		for _, r := range rels {
			f(s, r)
		}
	}
	return nil
}

func (c *cleaner) finish() (gen.CleanResult, error) {
	var links []gen.Removed
	for source, ids := range c.dropRel {
		rels, err := c.relsOf(source)
		if err != nil {
			return gen.CleanResult{}, err
		}
		if source != "/" && c.p.Has(source) && isXMLPart(c.p.ContentType(source)) {
			t, err := c.tree(source)
			if err != nil {
				return gen.CleanResult{}, err
			}
			removeRelUses(t, ids)
			for _, r := range unusedContentRels(t, rels) {
				if _, ok := ids[r]; !ok {
					ids[r] = ""
				}
			}
		}
		c.rels[source] = slices.DeleteFunc(rels, func(r Rel) bool {
			k, ok := ids[r.ID]
			if ok && r.External && k != "" {
				links = append(links, gen.Removed{Kind: k, Part: source, Count: 1})
			}
			return ok
		})
	}
	c.flush()
	if err := c.p.Prune(); err != nil {
		return gen.CleanResult{}, err
	}
	if c.normalize {
		c.record(RemovedPersonal, "/", c.p.NormalizeHeaders())
	}
	for _, l := range links {
		if l.Part == "/" || c.p.Has(l.Part) {
			c.record(l.Kind, l.Part, l.Count)
		}
	}
	slices.SortFunc(c.removed, func(a, b gen.Removed) int {
		return cmp.Or(strings.Compare(a.Part, b.Part), strings.Compare(string(a.Kind), string(b.Kind)))
	})
	main := c.p.ContentType(c.main)
	out, err := c.p.Save()
	if err != nil {
		return gen.CleanResult{}, err
	}
	if c.removed == nil {
		c.removed = []gen.Removed{}
	}
	return gen.CleanResult{
		Valid: true, Problems: []gen.FileProblem{}, File: gen.NewOptString(base64.StdEncoding.EncodeToString(out)),
		Extension: gen.NewOptString(extensionOf(main)), Removed: c.removed,
	}, nil
}

func unusedContentRels(doc *Node, rels []Rel) []string {
	used := map[string]bool{}
	doc.Walk(func(n *Node) bool {
		for _, a := range n.Attrs {
			if a.Space == NsR || (a.Space == NsO && a.Local == "relid") {
				used[a.Value] = true
			}
		}
		return true
	})
	var out []string
	for _, r := range rels {
		switch r.Kind {
		case "image", "oleObject", "package", "control", "video", "audio", "media":
			if !used[r.ID] {
				out = append(out, r.ID)
			}
		}
	}
	return out
}

func isXMLPart(ct string) bool { return strings.HasSuffix(ct, "xml") }

func removeRelUses(doc *Node, ids map[string]gen.RemovedKind) {
	type use struct {
		el   *Node
		attr int
	}
	var uses []use
	relAttrs(doc, func(el *Node, i int) {
		if _, ok := ids[el.Attrs[i].Value]; ok {
			uses = append(uses, use{el, i})
		}
	})
	gone := map[*Node]bool{}
	for _, u := range uses {
		if detached(u.el, gone) {
			continue
		}
		target, unwrap := relUseTarget(u.el)
		switch {
		case target == nil:
			name := u.el.Attrs[u.attr].Local
			u.el.RemoveAttrs(func(a Attr) bool { return a.Space == NsR && a.Local == name })
		case unwrap:
			target.Unwrap()
			gone[target] = true
		default:
			parent := target.Parent
			target.Remove()
			gone[target] = true
			for parent != nil && len(parent.Elems()) == 0 && (parent.Is(NsS, "oleObjects") || parent.Is(NsS, "controls") ||
				parent.Is(NsP, "controls") || parent.Is(NsS, "hyperlinks") || parent.Is(NsP, "custDataLst")) {
				next := parent.Parent
				parent.Remove()
				gone[parent] = true
				parent = next
			}
		}
	}
}

func detached(n *Node, gone map[*Node]bool) bool {
	for ; n != nil; n = n.Parent {
		if gone[n] {
			return true
		}
	}
	return false
}

func relUseTarget(el *Node) (*Node, bool) {
	for a := el; a != nil; a = a.Parent {
		switch {
		case a.Is(NsW, "object"), a.Is(NsP, "graphicFrame"):
			return wrapperOf(a), false
		case a.Is(NsS, "oleObject"), a.Is(NsS, "control"), a.Is(NsP, "control"):
			return wrapperOf(a), false
		}
	}
	switch el.Local {
	case "hyperlink":
		if el.Space == NsW {
			return el, true
		}
		return el, false
	case "tags", "custData":
		// p:tags and p:custData require r:id (ECMA-376 Part 1, PresentationML schema: CT_TagsData, CT_CustomerData), so the
		// element goes.
		if el.Space == NsP {
			return el, false
		}
	case "attachedTemplate", "subDoc", "videoFile", "audioFile", "quickTimeFile", "media", "hlinkClick",
		"hlinkHover", "hlinkMouseOver", "commentRel", "legacyDrawing", "legacyDrawingHF", "externalReference":
		return el, false
	}
	return nil, false
}

func wrapperOf(n *Node) *Node {
	for a := n.Parent; a != nil; a = a.Parent {
		if a.Is(NsMC, "AlternateContent") {
			return a
		}
		if a.Space != NsMC {
			break
		}
	}
	return n
}

func extensionOf(ct string) string {
	ct = strings.ToLower(ct)
	macro := strings.Contains(ct, "macroenabled")
	pick := func(plain, withMacros string) string {
		if macro {
			return withMacros
		}
		return plain
	}
	switch {
	case strings.Contains(ct, "word") && strings.Contains(ct, "template"):
		return pick("dotx", "dotm")
	case strings.Contains(ct, "word"):
		return pick("docx", "docm")
	case strings.Contains(ct, "excel.addin"):
		return "xlam"
	case strings.Contains(ct, "spreadsheetml.template"), strings.Contains(ct, "excel.template"):
		return pick("xltx", "xltm")
	case strings.Contains(ct, "spreadsheetml"), strings.Contains(ct, "excel"):
		return pick("xlsx", "xlsm")
	case strings.Contains(ct, "powerpoint.addin"):
		return "ppam"
	case strings.Contains(ct, "slideshow"):
		return pick("ppsx", "ppsm")
	case strings.Contains(ct, "presentationml.template"), strings.Contains(ct, "powerpoint.template"):
		return pick("potx", "potm")
	case strings.Contains(ct, "presentation"), strings.Contains(ct, "powerpoint"):
		return pick("pptx", "pptm")
	case strings.Contains(ct, "visio.template"):
		return pick("vstx", "vstm")
	case strings.Contains(ct, "visio.stencil"):
		return pick("vssx", "vssm")
	case strings.Contains(ct, "visio"):
		return pick("vsdx", "vsdm")
	}
	return ""
}

func plainContentType(ct string) string {
	const ox = "application/vnd.openxmlformats-officedocument."
	switch strings.ToLower(ct) {
	case "application/vnd.ms-word.document.macroenabled.main+xml":
		return ox + "wordprocessingml.document.main+xml"
	case "application/vnd.ms-word.template.macroenabledtemplate.main+xml":
		return ox + "wordprocessingml.template.main+xml"
	case "application/vnd.ms-excel.sheet.macroenabled.main+xml", "application/vnd.ms-excel.addin.macroenabled.main+xml":
		return ox + "spreadsheetml.sheet.main+xml"
	case "application/vnd.ms-excel.template.macroenabled.main+xml":
		return ox + "spreadsheetml.template.main+xml"
	case "application/vnd.ms-powerpoint.presentation.macroenabled.main+xml", "application/vnd.ms-powerpoint.addin.macroenabled.main+xml":
		return ox + "presentationml.presentation.main+xml"
	case "application/vnd.ms-powerpoint.slideshow.macroenabled.main+xml":
		return ox + "presentationml.slideshow.main+xml"
	case "application/vnd.ms-powerpoint.template.macroenabled.main+xml":
		return ox + "presentationml.template.main+xml"
	case "application/vnd.ms-visio.drawing.macroenabled.main+xml":
		return "application/vnd.ms-visio.drawing.main+xml"
	case "application/vnd.ms-visio.template.macroenabled.main+xml":
		return "application/vnd.ms-visio.template.main+xml"
	case "application/vnd.ms-visio.stencil.macroenabled.main+xml":
		return "application/vnd.ms-visio.stencil.main+xml"
	}
	return ct
}

func Sanitize(data []byte, l Limits, kinds []string) gen.CleanResult {
	res, err := sanitize(data, l, kinds)
	if err != nil {
		return gen.CleanResult{Valid: false, Problems: []gen.FileProblem{ProblemOf(err)}}
	}
	return res
}

func sanitize(data []byte, l Limits, kinds []string) (gen.CleanResult, error) {
	c, err := newCleaner(data, l)
	if err != nil {
		return gen.CleanResult{}, err
	}
	want := func(k string) bool { return contains(kinds, k) }
	if want("macros") {
		if err := c.macros(); err != nil {
			return gen.CleanResult{}, err
		}
	}
	err = c.eachRel(func(source string, r Rel) {
		switch {
		case want("hyperlinks") && r.Kind == "hyperlink" && r.External:
			c.drop(source, r, RemovedHyperlinks)
		case want("external") && r.External && r.Kind != "hyperlink":
			c.drop(source, r, RemovedExternal)
		case want("external") && (r.Kind == "connections" || r.Kind == "queryTable"):
			c.drop(source, r, RemovedExternal)
		case want("embedded") && (r.Kind == "oleObject" || r.Kind == "package" || r.Kind == "control" || r.Kind == "activeXControlBinary"):
			c.drop(source, r, RemovedEmbedded)
		}
	})
	if err != nil {
		return gen.CleanResult{}, err
	}
	if want("external") && c.kind == KindExcel {
		if err := c.externalWorkbooks(); err != nil {
			return gen.CleanResult{}, err
		}
	}
	if c.kind == KindWord {
		if want("external") {
			if err := c.wordFields([]string{"DDE", "DDEAUTO", "INCLUDETEXT", "INCLUDEPICTURE", "LINK", "IMPORT"}, RemovedExternal, nil); err != nil {
				return gen.CleanResult{}, err
			}
		}
		if want("hyperlinks") {
			if err := c.wordFields([]string{"HYPERLINK"}, RemovedHyperlinks, nil); err != nil {
				return gen.CleanResult{}, err
			}
		}
	}
	return c.finish()
}

func (c *cleaner) macros() error {
	var sheets []string
	err := c.eachRel(func(source string, r Rel) {
		switch r.Kind {
		case "vbaProject", "wordVbaData", "keyMapCustomizations", "attachedToolbars", "extensibility", "vbaProjectSignature":
			c.drop(source, r, RemovedMacros)
		case "xlMacrosheet", "xlIntlMacrosheet":
			sheets = append(sheets, r.ID)
		}
	})
	if err != nil {
		return err
	}
	if len(sheets) > 0 {
		if err := c.removeSheets(sheets, RemovedMacros); err != nil {
			return err
		}
	}
	if c.kind == KindWord {
		// A MACROBUTTON field runs a macro or a Word command when double-clicked (ISO/IEC 29500-1 17.16.5).
		if err := c.wordFields([]string{"MACROBUTTON"}, RemovedMacros, macroButtonText); err != nil {
			return err
		}
	}
	ct := c.p.ContentType(c.main)
	if plain := plainContentType(ct); plain != ct {
		c.p.SetContentType(c.main, plain)
		c.record(RemovedMacros, c.main, 1)
	}
	return nil
}

func (c *cleaner) removeSheets(relIDs []string, kind gen.RemovedKind) error {
	wb, err := c.tree(c.main)
	if err != nil {
		return err
	}
	root := wb.Root()
	sheetsEl := root.Child(NsS, "sheets")
	var names []string
	oldIndex := map[int]int{}
	idx, kept := 0, 0
	for _, s := range sheetsEl.Elems() {
		if !s.Is(NsS, "sheet") {
			continue
		}
		if contains(relIDs, s.Attr(NsR, "id")) {
			names = append(names, s.Attr("", "name"))
			s.Remove()
			oldIndex[idx] = -1
		} else {
			oldIndex[idx] = kept
			kept++
		}
		idx++
	}
	if len(names) == 0 {
		return nil
	}
	rels, err := c.relsOf(c.main)
	if err != nil {
		return err
	}
	for _, r := range rels {
		if contains(relIDs, r.ID) {
			c.drop(c.main, r, kind)
		}
		if r.Kind == "calcChain" {
			c.drop(c.main, r, kind)
		}
	}
	for _, d := range root.Path(NsS, "definedNames").Elems() {
		local := d.Attr("", "localSheetId")
		if i, err := strconv.Atoi(local); err == nil {
			if n, ok := oldIndex[i]; ok && n < 0 {
				d.Remove()
				continue
			} else if ok {
				d.SetAttr("", "localSheetId", "", strconv.Itoa(n))
			}
		}
		for _, name := range names {
			if refersToSheet(d.AllText(), name) {
				d.Remove()
				break
			}
		}
	}
	if dn := root.Child(NsS, "definedNames"); dn != nil && len(dn.Elems()) == 0 {
		dn.Remove()
	}
	for _, v := range root.Path(NsS, "bookViews").Elems() {
		for _, a := range []string{"activeTab", "firstSheet"} {
			if i, err := strconv.Atoi(v.Attr("", a)); err == nil && i >= kept {
				v.SetAttr("", a, "", "0")
			}
		}
	}
	c.record(kind, c.main, len(names))
	return c.stripFormulas(func(f string) bool {
		for _, n := range names {
			if refersToSheet(f, n) {
				return true
			}
		}
		return false
	}, kind)
}

// A reference into another sheet is Name! or 'Name'! with quotes doubled (ECMA-376 Part 1, 18.17 Formulas).
func refersToSheet(f, name string) bool {
	quoted := "'" + strings.ReplaceAll(name, "'", "''") + "'!"
	if strings.Contains(f, quoted) {
		return true
	}
	for i := 0; ; {
		j := strings.Index(f[i:], name+"!")
		if j < 0 {
			return false
		}
		j += i
		if j == 0 || !isTokenByte(f[j-1]) && f[j-1] != '\'' {
			return true
		}
		i = j + 1
	}
}

func (c *cleaner) stripFormulas(drop func(string) bool, kind gen.RemovedKind) error {
	rels, err := c.relsOf(c.main)
	if err != nil {
		return err
	}
	for _, r := range rels {
		if r.Kind != "worksheet" || r.External || !c.p.Has(r.Part) || c.dropRel[c.main][r.ID] != "" {
			continue
		}
		t, err := c.tree(r.Part)
		if err != nil {
			return err
		}
		n := 0
		shared := map[string]bool{}
		fs := t.Find(NsS, "f")
		for _, f := range fs {
			if drop(f.AllText()) {
				if f.Attr("", "t") == "shared" {
					shared[f.Attr("", "si")] = true
				}
				f.Remove()
				n++
			}
		}
		for _, f := range fs {
			if f.Parent != nil && f.Attr("", "t") == "shared" && shared[f.Attr("", "si")] {
				f.Remove()
				n++
			}
		}
		c.record(kind, r.Part, n)
	}
	return nil
}

func (c *cleaner) externalWorkbooks() error {
	rels, err := c.relsOf(c.main)
	if err != nil {
		return err
	}
	var linked []string
	for _, r := range rels {
		if r.Kind == "externalLink" {
			c.drop(c.main, r, RemovedExternal)
			linked = append(linked, r.ID)
		}
	}
	if len(linked) == 0 {
		return nil
	}
	wb, err := c.tree(c.main)
	if err != nil {
		return err
	}
	root := wb.Root()
	if er := root.Child(NsS, "externalReferences"); er != nil {
		er.Remove()
	}
	external := func(f string) bool {
		for i := 0; i+2 < len(f); i++ {
			if f[i] == '[' && f[i+1] >= '0' && f[i+1] <= '9' {
				j := i + 1
				for j < len(f) && f[j] >= '0' && f[j] <= '9' {
					j++
				}
				if j < len(f) && f[j] == ']' {
					return true
				}
			}
		}
		return false
	}
	for _, d := range root.Path(NsS, "definedNames").Elems() {
		if external(d.AllText()) {
			d.Remove()
			c.record(RemovedExternal, c.main, 1)
		}
	}
	for _, r := range rels {
		if r.Kind == "calcChain" {
			c.drop(c.main, r, RemovedExternal)
		}
	}
	return c.stripFormulas(external, RemovedExternal)
}

// macroButtonText is what a MACROBUTTON field shows: the instruction after the field name and the macro name
// (ISO/IEC 29500-1 17.16.5 field definitions, MACROBUTTON: MACROBUTTON MacroName DisplayText).
func macroButtonText(instr string) string {
	f := strings.Fields(instr)
	if len(f) < 3 {
		return ""
	}
	rest := strings.TrimSpace(instr)
	for _, w := range f[:2] {
		rest = strings.TrimSpace(strings.TrimPrefix(rest, w))
	}
	return rest
}

// textRun is a run of the text s with the run properties of like, xml:space preserved (ISO/IEC 29500-1 17.3.3 run content, t).
func textRun(like *Node, s string) *Node {
	r := NewElem(like.Prefix, "r", NsW)
	if p := like.Child(NsW, "rPr"); p != nil {
		r.Append(p.Clone())
	}
	t := NewElem(like.Prefix, "t", NsW, Attr{Prefix: "xml", Local: "space", Space: "http://www.w3.org/XML/1998/namespace", Value: "preserve"})
	t.Append(NewText(s))
	r.Append(t)
	return r
}

func (c *cleaner) wordFields(names []string, kind gen.RemovedKind, display func(string) string) error {
	parts, err := wordStories(c.p, c.main)
	if err != nil {
		return err
	}
	for _, part := range parts {
		t, err := c.tree(part)
		if err != nil {
			return err
		}
		n := 0
		for _, f := range t.Find(NsW, "fldSimple") {
			if fieldIs(f.Attr(NsW, "instr"), names) {
				if display != nil && len(f.Find(NsW, "t")) == 0 {
					if s := display(f.Attr(NsW, "instr")); s != "" {
						f.Append(textRun(f, s))
					}
				}
				f.Unwrap()
				n++
			}
		}
		n += removeComplexFields(t, names, display)
		c.record(kind, part, n)
	}
	return nil
}

func fieldIs(instr string, names []string) bool {
	f := strings.Fields(instr)
	return len(f) > 0 && contains(names, strings.ToUpper(f[0]))
}

// removeComplexFields handles fields of fldChar begin, instruction, separate, result, end (ISO/IEC 29500-1
// 17.16.18), which may span runs and paragraphs: the runs from begin to separate and the end run go.
func removeComplexFields(doc *Node, names []string, display func(string) string) int {
	runs := doc.Find(NsW, "r")
	type field struct {
		begin, sep int
		instr      strings.Builder
	}
	var stack []*field
	var drop []int
	n := 0
	for i, r := range runs {
		for _, k := range r.Elems() {
			switch {
			case k.Is(NsW, "fldChar"):
				switch k.Attr(NsW, "fldCharType") {
				case "begin":
					stack = append(stack, &field{begin: i, sep: -1})
				case "separate":
					if len(stack) > 0 {
						stack[len(stack)-1].sep = i
					}
				case "end":
					if len(stack) == 0 {
						continue
					}
					f := stack[len(stack)-1]
					stack = stack[:len(stack)-1]
					if fieldIs(f.instr.String(), names) {
						last := f.sep
						if last < 0 {
							last = i
							if display != nil {
								if s := display(f.instr.String()); s != "" {
									b := runs[f.begin]
									b.Parent.Insert(b.Index(), textRun(b, s))
								}
							}
						}
						for j := f.begin; j <= last; j++ {
							drop = append(drop, j)
						}
						drop = append(drop, i)
						n++
					}
				}
			case k.Is(NsW, "instrText"):
				if len(stack) > 0 {
					stack[len(stack)-1].instr.WriteString(k.AllText())
				}
			}
		}
	}
	for _, i := range drop {
		if runs[i].Parent != nil {
			runs[i].Remove()
		}
	}
	return n
}
