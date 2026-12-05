package ops

import (
	"strings"

	"github.com/ZhijieGears/office/gen"
)

func ReadVsdx(data []byte, l Limits) gen.VsdxResult {
	res, err := readVsdx(data, l)
	if err != nil {
		return gen.VsdxResult{Valid: false, Problems: []gen.FileProblem{ProblemOf(err)}}
	}
	return res
}

type vsdxMaster struct {
	name   string
	shapes map[string]*Node
	top    *Node
}

func readVsdx(data []byte, l Limits) (gen.VsdxResult, error) {
	p, main, err := OpenKind(data, l, KindVisio)
	if err != nil {
		return gen.VsdxResult{}, err
	}
	res := gen.VsdxResult{Valid: true, Problems: []gen.FileProblem{}, Pages: []gen.Page{}}
	masters := map[string]*vsdxMaster{}
	if mr, err := p.RelsByKind(main, "masters"); err != nil {
		return res, err
	} else if len(mr) > 0 {
		if !p.Has(mr[0].Part) {
			return res, fileErr(ProblemMalformed, "masters part %s missing", mr[0].Part)
		}
		if masters, err = readMasters(p, mr[0].Part); err != nil {
			return res, err
		}
	}
	pr, err := p.RelsByKind(main, "pages")
	if err != nil || len(pr) == 0 {
		return res, err
	}
	if !p.Has(pr[0].Part) {
		return res, fileErr(ProblemMalformed, "pages part %s missing", pr[0].Part)
	}
	doc, err := parsePart(p, pr[0].Part)
	if err != nil {
		return res, err
	}
	rels, err := relMap(p, pr[0].Part)
	if err != nil {
		return res, err
	}
	for _, pg := range doc.Root().Elems() {
		if !pg.Is(NsVisio, "Page") {
			continue
		}
		page := gen.Page{Name: nameOf(pg), Shapes: []gen.VsdxShape{}, Connects: []gen.Connect{}}
		if v := pg.Attr("", "Background"); v == "1" || v == "true" {
			page.Background = true
		}
		rel, ok := rels[pg.Child(NsVisio, "Rel").Attr(NsR, "id")]
		if !ok || rel.External || !p.Has(rel.Part) {
			return res, fileErr(ProblemMalformed, "page %s has no part", page.Name)
		}
		pd, err := parsePart(p, rel.Part)
		if err != nil {
			return res, err
		}
		root := pd.Root()
		addShapes(&page, root.Child(NsVisio, "Shapes"), "", nil, masters)
		for _, c := range root.Path(NsVisio, "Connects").Elems() {
			if c.Is(NsVisio, "Connect") {
				page.Connects = append(page.Connects, gen.Connect{From: c.Attr("", "FromSheet"), To: c.Attr("", "ToSheet")})
			}
		}
		res.Pages = append(res.Pages, page)
	}
	return res, nil
}

func nameOf(n *Node) string {
	if v := n.Attr("", "Name"); v != "" {
		return v
	}
	return n.Attr("", "NameU")
}

func readMasters(p *Package, part string) (map[string]*vsdxMaster, error) {
	out := map[string]*vsdxMaster{}
	doc, err := parsePart(p, part)
	if err != nil {
		return nil, err
	}
	rels, err := relMap(p, part)
	if err != nil {
		return nil, err
	}
	for _, m := range doc.Root().Elems() {
		if !m.Is(NsVisio, "Master") {
			continue
		}
		vm := &vsdxMaster{name: nameOf(m), shapes: map[string]*Node{}}
		if rel, ok := rels[m.Child(NsVisio, "Rel").Attr(NsR, "id")]; ok && !rel.External && p.Has(rel.Part) {
			md, err := parsePart(p, rel.Part)
			if err != nil {
				return nil, err
			}
			for _, s := range md.Root().Find(NsVisio, "Shape") {
				vm.shapes[s.Attr("", "ID")] = s
				if vm.top == nil {
					vm.top = s
				}
			}
		}
		out[m.Attr("", "ID")] = vm
	}
	return out, nil
}

// addShapes flattens a Shapes element. A shape inherits from its master shape
// (https://learn.microsoft.com/en-us/openspecs/sharepoint_protocols/ms-vsdx/, shape inheritance):
// a top-level shape names its master with Master, a shape inside a master instance with MasterShape.
func addShapes(page *gen.Page, shapes *Node, parent string, master *vsdxMaster, masters map[string]*vsdxMaster) {
	for _, s := range shapes.Elems() {
		if !s.Is(NsVisio, "Shape") {
			continue
		}
		m := master
		if id := s.Attr("", "Master"); id != "" {
			m = masters[id]
		}
		var inherit *Node
		if m != nil {
			if ms := s.Attr("", "MasterShape"); ms != "" {
				inherit = m.shapes[ms]
			} else if s.Attr("", "Master") != "" {
				inherit = m.top
			}
		}
		vs := gen.VsdxShape{ID: s.Attr("", "ID"), Name: optStr(nameOf(s))}
		if parent != "" {
			vs.Parent = gen.NewOptString(parent)
		}
		if m != nil && s.Attr("", "Master") != "" {
			vs.Master = optStr(m.name)
		}
		text := s.Child(NsVisio, "Text")
		if text == nil && inherit != nil {
			text = inherit.Child(NsVisio, "Text")
		}
		vs.Text = strings.TrimRight(text.AllText(), "\n")
		vs.Data = shapeData(s, inherit)
		page.Shapes = append(page.Shapes, vs)
		if sub := s.Child(NsVisio, "Shapes"); sub != nil {
			addShapes(page, sub, vs.ID, m, masters)
		}
	}
}

func shapeData(s, inherit *Node) []gen.ShapeData {
	type row struct {
		label, value string
		hasL, hasV   bool
	}
	var order []string
	rows := map[string]*row{}
	read := func(n *Node, local bool) {
		for _, sec := range n.Elems() {
			if !sec.Is(NsVisio, "Section") || sec.Attr("", "N") != "Property" {
				continue
			}
			for _, r := range sec.Elems() {
				if !r.Is(NsVisio, "Row") {
					continue
				}
				name := r.Attr("", "N")
				if name == "" {
					name = r.Attr("", "IX")
				}
				if local && r.Attr("", "Del") == "1" {
					delete(rows, name)
					continue
				}
				cur, ok := rows[name]
				if !ok {
					cur = &row{}
					rows[name] = cur
					order = append(order, name)
				}
				for _, c := range r.Elems() {
					if !c.Is(NsVisio, "Cell") {
						continue
					}
					switch c.Attr("", "N") {
					case "Label":
						cur.label, cur.hasL = c.Attr("", "V"), true
					case "Value":
						cur.value, cur.hasV = c.Attr("", "V"), true
					}
				}
			}
		}
	}
	if inherit != nil {
		read(inherit, false)
	}
	read(s, true)
	var out []gen.ShapeData
	for _, name := range order {
		r, ok := rows[name]
		if !ok {
			continue
		}
		d := gen.ShapeData{Name: strings.TrimPrefix(name, "Prop."), Value: r.value}
		if r.hasL {
			d.Label = gen.NewOptString(r.label)
		}
		out = append(out, d)
	}
	return out
}
