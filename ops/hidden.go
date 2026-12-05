package ops

import (
	"strconv"
	"strings"

	"github.com/ZhijieGears/office/gen"
)

const (
	nsCP      = "http://schemas.openxmlformats.org/package/2006/metadata/core-properties"
	nsDCTerms = "http://purl.org/dc/terms/"
)

func RemoveHidden(data []byte, l Limits, kinds []string, randomize bool) gen.CleanResult {
	res, err := removeHidden(data, l, kinds, randomize)
	if err != nil {
		return gen.CleanResult{Valid: false, Problems: []gen.FileProblem{ProblemOf(err)}}
	}
	return res
}

func removeHidden(data []byte, l Limits, kinds []string, randomize bool) (gen.CleanResult, error) {
	c, err := newCleaner(data, l)
	if err != nil {
		return gen.CleanResult{}, err
	}
	want := func(k string) bool { return contains(kinds, k) }
	steps := []struct {
		kind string
		run  func() error
	}{
		{"metadata", c.metadata},
		{"revisions", c.revisions},
		{"comments", c.comments},
		{"hidden", c.hidden},
		{"notes", c.notes},
		{"personal", c.personal},
		{"labels", c.labels},
	}
	if want("metadata") || want("labels") {
		if err := c.customProperties(want("metadata"), want("labels")); err != nil {
			return gen.CleanResult{}, err
		}
	}
	for _, s := range steps {
		if want(s.kind) {
			if err := s.run(); err != nil {
				return gen.CleanResult{}, err
			}
		}
	}
	if randomize {
		if err := c.randomizeIDs(); err != nil {
			return gen.CleanResult{}, err
		}
	}
	return c.finish()
}

func (c *cleaner) metadata() error {
	err := c.eachRel(func(source string, r Rel) {
		switch r.Kind {
		case "customXml", "thumbnail", "tags":
			c.drop(source, r, RemovedMetadata)
		}
	})
	if err != nil {
		return err
	}
	rels, err := c.relsOf("/")
	if err != nil {
		return err
	}
	for _, r := range rels {
		if r.External || !c.p.Has(r.Part) {
			continue
		}
		switch r.Kind {
		case "core-properties":
			t, err := c.tree(r.Part)
			if err != nil {
				return err
			}
			n := 0
			for _, e := range t.Root().Elems() {
				if e.Space != nsDCTerms || e.Local != "created" && e.Local != "modified" {
					e.Remove()
					n++
				}
			}
			c.record(RemovedMetadata, r.Part, n)
		case "extended-properties":
			t, err := c.tree(r.Part)
			if err != nil {
				return err
			}
			n := 0
			for _, e := range t.Root().Elems() {
				if e.Local != "Application" {
					e.Remove()
					n++
				}
			}
			c.record(RemovedMetadata, r.Part, n)
		}
	}
	if c.kind == KindWord {
		settings, t, err := c.settings()
		if err != nil || t == nil {
			return err
		}
		if dv := t.Root().Child(NsW, "docVars"); dv != nil {
			dv.Remove()
			c.record(RemovedMetadata, settings, 1)
		}
	}
	return nil
}

func (c *cleaner) settings() (string, *Node, error) {
	part, err := c.story("settings")
	if err != nil || part == "" {
		return "", nil, err
	}
	t, err := c.tree(part)
	return part, t, err
}

func (c *cleaner) revisions() error {
	switch c.kind {
	case KindWord:
		parts, err := wordStories(c.p, c.main)
		if err != nil {
			return err
		}
		for _, part := range parts {
			t, err := c.tree(part)
			if err != nil {
				return err
			}
			c.record(RemovedRevisions, part, AcceptTree(t))
		}
	case KindExcel:
		return c.eachRel(func(source string, r Rel) {
			if r.Kind == "revisionHeaders" || r.Kind == "usernames" {
				c.drop(source, r, RemovedRevisions)
			}
		})
	case KindPowerPoint, KindVisio, KindOther:
	}
	return nil
}

func (c *cleaner) comments() error {
	commentSheets := map[string]bool{}
	err := c.eachRel(func(source string, r Rel) {
		switch r.Kind {
		case "comments", "commentsExtended", "commentsIds", "commentsExtensible", "people", "threadedComment",
			"person", "commentAuthors", "authors":
			c.drop(source, r, RemovedComments)
			if r.Kind == "comments" && c.kind == KindExcel {
				commentSheets[source] = true
			}
		}
	})
	if err != nil {
		return err
	}
	switch c.kind {
	case KindWord:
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
			for _, e := range t.Find(NsW, "commentRangeStart") {
				e.Remove()
				n++
			}
			for _, e := range t.Find(NsW, "commentRangeEnd") {
				e.Remove()
			}
			for _, e := range t.Find(NsW, "commentReference") {
				if r := e.Parent; r != nil && r.Is(NsW, "r") {
					r.Remove()
				} else {
					e.Remove()
				}
			}
			c.record(RemovedComments, part, n)
		}
	case KindExcel:
		for sheet := range commentSheets {
			t, err := c.tree(sheet)
			if err != nil {
				return err
			}
			if t.Root().Child(NsS, "controls") != nil {
				continue
			}
			rels, err := c.relsOf(sheet)
			if err != nil {
				return err
			}
			if ld := t.Root().Child(NsS, "legacyDrawing"); ld != nil {
				for _, r := range rels {
					if r.ID == ld.Attr(NsR, "id") {
						c.drop(sheet, r, RemovedComments)
					}
				}
			}
		}
	case KindPowerPoint, KindVisio, KindOther:
	}
	return nil
}

func (c *cleaner) hidden() error {
	switch c.kind {
	case KindWord:
		// The glossary document holds building blocks and AutoText entries (ECMA-376 Part 1, 17.12 Glossary Document).
		rels, err := c.relsOf(c.main)
		if err != nil {
			return err
		}
		for _, r := range rels {
			if r.Kind == "glossaryDocument" {
				c.drop(c.main, r, RemovedHidden)
			}
		}
		return c.hiddenText()
	case KindExcel:
		return c.hiddenCells()
	case KindPowerPoint:
		return c.hiddenSlides()
	case KindVisio, KindOther:
	}
	return nil
}

// Hidden text is w:vanish on the run or on its character style (ECMA-376 Part 1, 17.3.2.41 vanish).
func (c *cleaner) hiddenText() error {
	hiddenStyles := map[string]bool{}
	if part, err := c.story("styles"); err != nil {
		return err
	} else if part != "" {
		t, err := c.tree(part)
		if err != nil {
			return err
		}
		for _, s := range t.Root().Elems() {
			if s.Is(NsW, "style") && s.Attr(NsW, "type") == "character" && s.Child(NsW, "rPr").On(NsW, "vanish") {
				hiddenStyles[s.Attr(NsW, "styleId")] = true
			}
		}
	}
	hidden := func(rpr *Node) bool {
		if rpr == nil {
			return false
		}
		if _, ok := rpr.Val(NsW, "vanish"); ok {
			return rpr.On(NsW, "vanish")
		}
		st, _ := rpr.Val(NsW, "rStyle")
		return hiddenStyles[st]
	}
	parts, err := wordStories(c.p, c.main)
	if err != nil {
		return err
	}
	for _, part := range parts {
		if c.p.ContentType(part) == ctWord+"styles+xml" || c.p.ContentType(part) == ctWord+"numbering+xml" {
			continue
		}
		t, err := c.tree(part)
		if err != nil {
			return err
		}
		n := 0
		for _, r := range t.Find(NsW, "r") {
			if hidden(r.Child(NsW, "rPr")) {
				r.Remove()
				n++
			}
		}
		for _, p := range t.Find(NsW, "p") {
			ppr := p.Child(NsW, "pPr")
			if !hidden(ppr.Child(NsW, "rPr")) || ppr.Child(NsW, "sectPr") != nil || paraText(p) != "" || len(p.Find(NsW, "drawing")) > 0 {
				continue
			}
			if parent := p.Parent; parent != nil && len(parent.Find(NsW, "p")) > 1 {
				p.Remove()
				n++
			}
		}
		c.record(RemovedHidden, part, n)
	}
	return nil
}

func (c *cleaner) hiddenCells() error {
	wb, err := c.tree(c.main)
	if err != nil {
		return err
	}
	var ids []string
	for _, s := range wb.Root().Path(NsS, "sheets").Elems() {
		if st := s.Attr("", "state"); st == "hidden" || st == "veryHidden" {
			ids = append(ids, s.Attr(NsR, "id"))
		}
	}
	if err := c.removeSheets(ids, RemovedHidden); err != nil {
		return err
	}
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
		var cols [][2]int
		for _, col := range t.Root().Path(NsS, "cols").Elems() {
			if v := col.Attr("", "hidden"); v == "1" || v == "true" {
				lo, _ := strconv.Atoi(col.Attr("", "min"))
				hi, _ := strconv.Atoi(col.Attr("", "max"))
				cols = append(cols, [2]int{lo, hi})
			}
		}
		n := 0
		rowNum := 0
		for _, row := range t.Root().Path(NsS, "sheetData").Elems() {
			if v, err := strconv.Atoi(row.Attr("", "r")); err == nil {
				rowNum = v
			} else {
				rowNum++
			}
			rowHidden := row.Attr("", "hidden") == "1" || row.Attr("", "hidden") == "true"
			colNum := 0
			for _, cell := range row.Elems() {
				if col, _, ok := parseRef(strings.ReplaceAll(cell.Attr("", "r"), "$", "")); ok {
					colNum = col
				} else {
					colNum++
				}
				if rowHidden || inRanges(colNum, cols) {
					cell.Remove()
					n++
				}
			}
		}
		c.record(RemovedHidden, r.Part, n)
		if n > 0 {
			for _, r := range rels {
				if r.Kind == "calcChain" {
					c.drop(c.main, r, RemovedHidden)
				}
			}
		}
	}
	return nil
}

func inRanges(n int, ranges [][2]int) bool {
	for _, r := range ranges {
		if n >= r[0] && n <= r[1] {
			return true
		}
	}
	return false
}

func (c *cleaner) hiddenSlides() error {
	pres, err := c.tree(c.main)
	if err != nil {
		return err
	}
	rels, err := c.relsOf(c.main)
	if err != nil {
		return err
	}
	byID := map[string]Rel{}
	for _, r := range rels {
		byID[r.ID] = r
	}
	var gone, goneIDs []string
	for _, s := range pres.Root().Path(NsP, "sldIdLst").Elems() {
		r, ok := byID[s.Attr(NsR, "id")]
		if !ok || r.External || !c.p.Has(r.Part) {
			continue
		}
		t, err := c.tree(r.Part)
		if err != nil {
			return err
		}
		if v := t.Root().Attr("", "show"); v == "0" || v == "false" {
			s.Remove()
			gone = append(gone, r.ID)
			goneIDs = append(goneIDs, s.Attr("", "id"))
			c.drop(c.main, r, RemovedHidden)
		}
	}
	// Sections list their slides by slide ID ([MS-PPTX] p14:sectionLst).
	for _, s := range pres.Find(NsP14, "sldId") {
		if contains(goneIDs, s.Attr("", "id")) {
			s.Remove()
		}
	}
	for _, cs := range pres.Root().Path(NsP, "custShowLst").Elems() {
		for _, s := range cs.Path(NsP, "sldLst").Elems() {
			if contains(gone, s.Attr(NsR, "id")) {
				s.Remove()
			}
		}
	}
	return nil
}

func (c *cleaner) notes() error {
	if c.kind != KindPowerPoint {
		return nil
	}
	return c.eachRel(func(source string, r Rel) {
		if r.Kind == "notesSlide" {
			c.drop(source, r, RemovedNotes)
		}
	})
}

// Session IDs are the w:rsid* attributes, the w:rsid element of a style (ECMA-376 Part 1, 17.7.4.14) and w:rsids;
// w:removePersonalInformation asks Word to drop personal information on save (17.15.1 Document Settings).
func (c *cleaner) personal() error {
	c.normalize = true
	if err := c.settingsParts(); err != nil {
		return err
	}
	if c.kind != KindWord {
		return nil
	}
	parts, err := wordStories(c.p, c.main)
	if err != nil {
		return err
	}
	settings, st, err := c.settings()
	if err != nil {
		return err
	}
	if settings != "" {
		parts = append(parts, settings)
	}
	for _, part := range parts {
		t, err := c.tree(part)
		if err != nil {
			return err
		}
		n := 0
		for _, e := range t.Find(NsW, "rsid") {
			e.Remove()
			n++
		}
		t.Walk(func(e *Node) bool {
			if e.Kind == ElemNode {
				n += e.RemoveAttrs(func(a Attr) bool { return a.Space == NsW && strings.HasPrefix(a.Local, "rsid") })
			}
			return true
		})
		c.record(RemovedPersonal, part, n)
	}
	if st == nil {
		return nil
	}
	root := st.Root()
	if r := root.Child(NsW, "rsids"); r != nil {
		r.Remove()
		c.record(RemovedPersonal, settings, 1)
	}
	if root.Child(NsW, "removePersonalInformation") == nil {
		// CT_Settings (ISO/IEC 29500-1 17.15.1.78) orders writeProtection, view, zoom before
		// removePersonalInformation.
		at := 0
		for i, e := range root.Children {
			if e.Is(NsW, "writeProtection") || e.Is(NsW, "view") || e.Is(NsW, "zoom") {
				at = i + 1
			}
		}
		root.Insert(at, NewElem(root.Prefix, "removePersonalInformation", NsW))
		c.record(RemovedPersonal, settings, 1)
	}
	return nil
}

// settingsParts removes the printer settings, Word's web settings and PowerPoint's view properties, and empties
// PowerPoint's presentation properties, as mat2 0.15.0 drops them (libmat2/office.py files_to_omit). The presentation
// properties part is emptied rather than removed: PowerPoint writes one in every presentation, and every child of
// p:presentationPr is optional (ECMA-376 Part 1, PresentationML schema: CT_PresentationProperties).
func (c *cleaner) settingsParts() error {
	var props []string
	err := c.eachRel(func(source string, r Rel) {
		switch r.Kind {
		case "printerSettings", "webSettings", "viewProps":
			c.drop(source, r, RemovedPersonal)
		case "presProps":
			if !r.External && c.p.Has(r.Part) {
				props = append(props, r.Part)
			}
		}
	})
	if err != nil {
		return err
	}
	for _, part := range props {
		t, err := c.tree(part)
		if err != nil {
			return err
		}
		n := 0
		for _, e := range t.Root().Elems() {
			e.Remove()
			n++
		}
		c.record(RemovedPersonal, part, n)
	}
	return nil
}

// labels removes the sensitivity label part, the target of a classificationlabels relationship of the package
// ([MS-OI29500] section 3.4.1.5 Sensitivity Label Information Part; [MS-OFFCRYPTO] section 2.6.2 LabelInfo
// Stream Locations).
func (c *cleaner) labels() error {
	rels, err := c.relsOf("/")
	if err != nil {
		return err
	}
	for _, r := range rels {
		if r.Kind == "classificationlabels" {
			c.drop("/", r, RemovedLabels)
		}
	}
	return nil
}

// customProperties removes the custom document properties: the legacy sensitivity labels, properties named
// MSIP_Label_* ([MS-OFFCRYPTO] section 2.6.3 LabelInfo versus Custom Document Properties), under labels, the rest
// under metadata. The part goes when no property is left.
func (c *cleaner) customProperties(metadata, labels bool) error {
	rels, err := c.relsOf("/")
	if err != nil {
		return err
	}
	for _, r := range rels {
		if r.Kind != "custom-properties" || r.External || !c.p.Has(r.Part) {
			continue
		}
		t, err := c.tree(r.Part)
		if err != nil {
			return err
		}
		left := 0
		for _, e := range t.Root().Elems() {
			kind, remove := RemovedMetadata, metadata
			if strings.HasPrefix(e.Attr("", "name"), "MSIP_Label_") {
				kind, remove = RemovedLabels, labels
			}
			if !remove {
				left++
				continue
			}
			e.Remove()
			c.record(kind, r.Part, 1)
		}
		if left == 0 {
			c.forget("/", r, RemovedMetadata)
		}
	}
	return nil
}
