package ops

import (
	"encoding/base64"

	"github.com/ZhijieGears/office/gen"
)

func AcceptRevisions(data []byte, l Limits) gen.AcceptResult {
	p, main, err := OpenKind(data, l, KindWord)
	if err == nil {
		var n int
		if n, err = acceptPackage(p, main); err == nil {
			var out []byte
			if out, err = p.Save(); err == nil {
				return gen.AcceptResult{Valid: true, Problems: []gen.FileProblem{}, File: gen.NewOptString(base64.StdEncoding.EncodeToString(out)), Accepted: gen.NewOptInt(n)}
			}
		}
	}
	return gen.AcceptResult{Valid: false, Problems: []gen.FileProblem{ProblemOf(err)}}
}

func wordStories(p *Package, main string) ([]string, error) {
	out := []string{main}
	rels, err := p.Rels(main)
	if err != nil {
		return nil, err
	}
	for _, r := range rels {
		switch r.Kind {
		case "header", "footer", "footnotes", "endnotes", "comments", "styles", "numbering":
			if !r.External && p.Has(r.Part) && !contains(out, r.Part) {
				out = append(out, r.Part)
			}
		}
	}
	return out, nil
}

func editParts(p *Package, parts []string, edit func(part string, doc *Node) (int, error)) (int, error) {
	total := 0
	for _, part := range parts {
		doc, err := parsePart(p, part)
		if err != nil {
			return 0, err
		}
		n, err := edit(part, doc)
		if err != nil {
			return 0, err
		}
		if n > 0 {
			p.Write(part, doc.Bytes())
			total += n
		}
	}
	return total, nil
}

func acceptPackage(p *Package, main string) (int, error) {
	parts, err := wordStories(p, main)
	if err != nil {
		return 0, err
	}
	return editParts(p, parts, func(_ string, doc *Node) (int, error) { return AcceptTree(doc), nil })
}

// AcceptTree accepts the tracked changes of a WordprocessingML part (ISO/IEC 29500-1 17.13.5) and gives how
// many there were.
func AcceptTree(doc *Node) int {
	var merge []*Node
	n := acceptIn(doc, &merge)
	for _, p := range merge {
		joinWithNext(p)
	}
	return n
}

func acceptIn(n *Node, merge *[]*Node) int {
	count := 0
	for _, c := range append([]*Node(nil), n.Children...) {
		if c.Kind != ElemNode {
			continue
		}
		if c.Space != NsW {
			count += acceptIn(c, merge)
			continue
		}
		parent := n.Local
		switch c.Local {
		case "tr":
			if m := c.Child(NsW, "trPr").Child(NsW, "del"); m != nil {
				c.Remove()
				count++
				continue
			}
			count += acceptIn(c, merge)
			continue
		case "tc":
			if m := c.Child(NsW, "tcPr").Child(NsW, "cellDel"); m != nil {
				c.Remove()
				count++
				continue
			}
			count += acceptIn(c, merge)
			continue
		}
		switch c.Local {
		case "ins", "moveTo":
			switch parent {
			case "rPr", "trPr":
				c.Remove()
			default:
				count += acceptIn(c, merge)
				c.Unwrap()
			}
			count++
		case "del", "moveFrom":
			switch parent {
			case "rPr":
				if pp := n.Parent; pp.Is(NsW, "pPr") && pp.Parent.Is(NsW, "p") && pp.Child(NsW, "sectPr") == nil {
					*merge = append(*merge, pp.Parent)
				}
				c.Remove()
			default:
				c.Remove()
			}
			count++
		case "cellIns", "cellMerge", "rPrChange", "pPrChange", "sectPrChange", "tblPrChange", "trPrChange",
			"tcPrChange", "tblGridChange", "numberingChange", "tblPrExChange":
			c.Remove()
			count++
		case "moveFromRangeStart", "moveFromRangeEnd", "moveToRangeStart", "moveToRangeEnd",
			"customXmlInsRangeStart", "customXmlInsRangeEnd", "customXmlDelRangeStart", "customXmlDelRangeEnd",
			"customXmlMoveFromRangeStart", "customXmlMoveFromRangeEnd", "customXmlMoveToRangeStart", "customXmlMoveToRangeEnd":
			c.Remove()
		default:
			count += acceptIn(c, merge)
		}
	}
	return count
}

func joinWithNext(p *Node) {
	if p.Parent == nil {
		return
	}
	var next *Node
	for _, s := range p.Parent.Children[p.Index()+1:] {
		if s.Kind != ElemNode {
			continue
		}
		if s.Is(NsW, "p") {
			next = s
			break
		}
		if s.Space == NsW && (s.Local == "bookmarkStart" || s.Local == "bookmarkEnd" || s.Local == "commentRangeStart" ||
			s.Local == "commentRangeEnd" || s.Local == "permStart" || s.Local == "permEnd" || s.Local == "proofErr") {
			continue
		}
		return
	}
	if next == nil {
		return
	}
	var moved []*Node
	for _, c := range p.Children {
		if !c.Is(NsW, "pPr") {
			moved = append(moved, c)
		}
	}
	at := 0
	if len(next.Children) > 0 {
		for i, c := range next.Children {
			if c.Is(NsW, "pPr") {
				at = i + 1
			}
		}
	}
	next.Insert(at, moved...)
	next.dirty = next.dirty || next.selfClose
	p.Remove()
}
