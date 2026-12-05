package ops

import (
	"bytes"
	"encoding/xml"
	"errors"
	"io"
	"strings"
	"unicode/utf16"
)

type Node struct {
	Kind     NodeKind
	Space    string
	Local    string
	Prefix   string
	Attrs    []Attr
	Text     string
	Children []*Node
	Parent   *Node

	raw       []byte
	dirty     bool
	selfClose bool
}

type NodeKind uint8

const (
	ElemNode NodeKind = iota
	TextNode
	OtherNode
)

type Attr struct {
	Prefix, Local, Space, Value string
}

// ParseXML parses a part, refusing a document type declaration (ISO/IEC 29500-2 8.1.4 does not allow one).
func ParseXML(b []byte) (*Node, error) {
	b = utf8XML(b)
	d := xml.NewDecoder(bytes.NewReader(b))
	d.Strict = true
	d.CharsetReader = func(_ string, r io.Reader) (io.Reader, error) { return r, nil }
	doc := &Node{Kind: OtherNode}
	cur := doc
	scopes := []map[string]string{{"xml": "http://www.w3.org/XML/1998/namespace"}}
	var prev int64
	for {
		tok, err := d.RawToken()
		if errors.Is(err, io.EOF) {
			break
		}
		if err != nil {
			return nil, fileErr(ProblemMalformed, "xml: %v", err)
		}
		off := d.InputOffset()
		raw := b[prev:off]
		prev = off
		switch t := tok.(type) {
		case xml.StartElement:
			scope := scopes[len(scopes)-1]
			for _, a := range t.Attr {
				if a.Name.Space == "xmlns" || (a.Name.Space == "" && a.Name.Local == "xmlns") {
					next := make(map[string]string, len(scope)+2)
					for k, v := range scope {
						next[k] = v
					}
					scope = next
					break
				}
			}
			for _, a := range t.Attr {
				if a.Name.Space == "xmlns" {
					scope[a.Name.Local] = canonicalNS(a.Value)
				} else if a.Name.Space == "" && a.Name.Local == "xmlns" {
					scope[""] = canonicalNS(a.Value)
				}
			}
			scopes = append(scopes, scope)
			n := &Node{
				Kind: ElemNode, Prefix: t.Name.Space, Local: t.Name.Local, Space: scope[t.Name.Space], Parent: cur,
				raw: raw, selfClose: bytes.HasSuffix(raw, []byte("/>")),
			}
			for _, a := range t.Attr {
				at := Attr{Prefix: a.Name.Space, Local: a.Name.Local, Value: a.Value}
				if a.Name.Space != "" && a.Name.Space != "xmlns" {
					at.Space = scope[a.Name.Space]
				}
				n.Attrs = append(n.Attrs, at)
			}
			cur.Children = append(cur.Children, n)
			cur = n
		case xml.EndElement:
			if cur == doc || t.Name.Space != cur.Prefix || t.Name.Local != cur.Local {
				return nil, fileErr(ProblemMalformed, "xml: unexpected end element %s", t.Name.Local)
			}
			cur = cur.Parent
			scopes = scopes[:len(scopes)-1]
		case xml.CharData:
			cur.Children = append(cur.Children, &Node{Kind: TextNode, Text: string(t), raw: raw, Parent: cur})
		case xml.Directive:
			return nil, fileErr(ProblemDTD, "document type declaration")
		default:
			cur.Children = append(cur.Children, &Node{Kind: OtherNode, raw: raw, Parent: cur})
		}
	}
	if cur != doc || doc.Root() == nil {
		return nil, fileErr(ProblemMalformed, "xml: unclosed element or no root")
	}
	return doc, nil
}

// utf8XML turns a UTF-16 part (allowed by ISO/IEC 29500-2 8.1.4) into UTF-8 and its declaration with it.
func utf8XML(b []byte) []byte {
	b = bytes.TrimPrefix(b, []byte{0xEF, 0xBB, 0xBF})
	if len(b) < 2 || (b[0] != 0xFF || b[1] != 0xFE) && (b[0] != 0xFE || b[1] != 0xFF) {
		return b
	}
	le := b[0] == 0xFF
	u := make([]uint16, 0, len(b)/2)
	for i := 2; i+1 < len(b); i += 2 {
		if le {
			u = append(u, uint16(b[i])|uint16(b[i+1])<<8)
		} else {
			u = append(u, uint16(b[i])<<8|uint16(b[i+1]))
		}
	}
	s := string(utf16.Decode(u))
	if strings.HasPrefix(s, "<?xml") {
		if end := strings.Index(s, "?>"); end > 0 {
			decl := s[:end]
			for _, q := range []string{`"`, `'`} {
				if i := strings.Index(decl, "encoding="+q); i >= 0 {
					j := strings.Index(decl[i+10:], q)
					decl = decl[:i] + "encoding=" + q + "UTF-8" + q + decl[i+10+j+1:]
				}
			}
			s = decl + s[end:]
		}
	}
	return []byte(s)
}

// canonicalNS maps the strict namespaces of ISO/IEC 29500-1 to their transitional equivalents, so one
// comparison covers both.
func canonicalNS(ns string) string {
	rest, ok := strings.CutPrefix(ns, "http://purl.oclc.org/ooxml/")
	if !ok {
		return ns
	}
	switch rest {
	case "wordprocessingml/main":
		return NsW
	case "officeDocument/relationships":
		return NsR
	case "drawingml/main":
		return NsA
	case "presentationml/main":
		return NsP
	case "spreadsheetml/main":
		return NsS
	case "drawingml/wordprocessingDrawing":
		return NsWP
	case "drawingml/picture":
		return "http://schemas.openxmlformats.org/drawingml/2006/picture"
	case "officeDocument/extendedProperties":
		return "http://schemas.openxmlformats.org/officeDocument/2006/extended-properties"
	case "officeDocument/customProperties":
		return "http://schemas.openxmlformats.org/officeDocument/2006/custom-properties"
	}
	return ns
}

const (
	NsW     = "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
	NsR     = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
	NsA     = "http://schemas.openxmlformats.org/drawingml/2006/main"
	NsP     = "http://schemas.openxmlformats.org/presentationml/2006/main"
	NsP14   = "http://schemas.microsoft.com/office/powerpoint/2010/main"
	NsS     = "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
	NsWP    = "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"
	NsV     = "urn:schemas-microsoft-com:vml"
	NsO     = "urn:schemas-microsoft-com:office:office"
	NsMC    = "http://schemas.openxmlformats.org/markup-compatibility/2006"
	NsVisio = "http://schemas.microsoft.com/office/visio/2012/main"
)

func (n *Node) Root() *Node {
	for _, c := range n.Children {
		if c.Kind == ElemNode {
			return c
		}
	}
	return nil
}

func (n *Node) Is(space, local string) bool {
	return n != nil && n.Kind == ElemNode && n.Local == local && n.Space == space
}

func (n *Node) Elems() []*Node {
	if n == nil {
		return nil
	}
	out := make([]*Node, 0, len(n.Children))
	for _, c := range n.Children {
		if c.Kind == ElemNode {
			out = append(out, c)
		}
	}
	return out
}

func (n *Node) Child(space, local string) *Node {
	if n == nil {
		return nil
	}
	for _, c := range n.Children {
		if c.Is(space, local) {
			return c
		}
	}
	return nil
}

func (n *Node) Path(space string, locals ...string) *Node {
	for _, l := range locals {
		n = n.Child(space, l)
	}
	return n
}

func (n *Node) Attr(space, local string) string {
	if n == nil {
		return ""
	}
	for _, a := range n.Attrs {
		if a.Local == local && a.Space == space && a.Prefix != "xmlns" {
			return a.Value
		}
	}
	return ""
}

func (n *Node) HasAttr(space, local string) bool {
	for _, a := range n.Attrs {
		if a.Local == local && a.Space == space && a.Prefix != "xmlns" {
			return true
		}
	}
	return false
}

func (n *Node) Val(space, local string) (string, bool) {
	c := n.Child(space, local)
	if c == nil {
		return "", false
	}
	if v := c.Attr(space, "val"); v != "" || c.HasAttr(space, "val") {
		return v, true
	}
	return c.Attr("", "val"), true
}

// On reads an OOXML on/off property (ISO/IEC 29500-1 17.17.4 ST_OnOff): present without val, or true, 1, on.
func (n *Node) On(space, local string) bool {
	v, ok := n.Val(space, local)
	return ok && (v == "" || v == "true" || v == "1" || v == "on")
}

func (n *Node) SetAttr(prefix, local, space, value string) {
	for i, a := range n.Attrs {
		if a.Local == local && a.Space == space && a.Prefix != "xmlns" {
			n.Attrs[i].Value = value
			n.dirty = true
			return
		}
	}
	n.Attrs = append(n.Attrs, Attr{Prefix: prefix, Local: local, Space: space, Value: value})
	n.dirty = true
}

func (n *Node) RemoveAttrs(drop func(Attr) bool) int {
	k := 0
	out := n.Attrs[:0]
	for _, a := range n.Attrs {
		if a.Prefix != "xmlns" && drop(a) {
			k++
			continue
		}
		out = append(out, a)
	}
	n.Attrs = out
	if k > 0 {
		n.dirty = true
	}
	return k
}

func (n *Node) AllText() string {
	var b strings.Builder
	n.Walk(func(c *Node) bool {
		if c.Kind == TextNode {
			b.WriteString(c.Text)
		}
		return true
	})
	return b.String()
}

func (n *Node) Walk(f func(*Node) bool) {
	if n == nil || !f(n) {
		return
	}
	for _, c := range n.Children {
		c.Walk(f)
	}
}

func (n *Node) Find(space, local string) []*Node {
	var out []*Node
	n.Walk(func(c *Node) bool {
		if c.Is(space, local) {
			out = append(out, c)
		}
		return true
	})
	return out
}

func (n *Node) Remove() {
	p := n.Parent
	if p == nil {
		return
	}
	for i, c := range p.Children {
		if c == n {
			p.Children = append(p.Children[:i:i], p.Children[i+1:]...)
			break
		}
	}
	n.Parent = nil
}

func (n *Node) Unwrap() {
	p := n.Parent
	for i, c := range p.Children {
		if c == n {
			for _, k := range n.Children {
				k.Parent = p
			}
			p.Children = append(p.Children[:i:i], append(n.Children, p.Children[i+1:]...)...)
			break
		}
	}
	n.Parent = nil
}

func (n *Node) Insert(i int, nodes ...*Node) {
	for _, k := range nodes {
		k.Parent = n
	}
	n.Children = append(n.Children[:i:i], append(nodes, n.Children[i:]...)...)
}

func (n *Node) Append(nodes ...*Node) { n.Insert(len(n.Children), nodes...) }

func (n *Node) Index() int {
	for i, c := range n.Parent.Children {
		if c == n {
			return i
		}
	}
	return -1
}

func NewElem(prefix, local, space string, attrs ...Attr) *Node {
	return &Node{Kind: ElemNode, Prefix: prefix, Local: local, Space: space, Attrs: attrs, dirty: true}
}

func NewText(s string) *Node { return &Node{Kind: TextNode, Text: s} }

func (n *Node) Clone() *Node {
	c := *n
	c.Parent = nil
	c.Attrs = append([]Attr(nil), n.Attrs...)
	c.Children = make([]*Node, len(n.Children))
	for i, k := range n.Children {
		c.Children[i] = k.Clone()
		c.Children[i].Parent = &c
	}
	return &c
}

func (n *Node) Bytes() []byte {
	var b bytes.Buffer
	n.write(&b)
	return b.Bytes()
}

func (n *Node) write(b *bytes.Buffer) {
	switch n.Kind {
	case TextNode:
		if n.raw != nil {
			b.Write(n.raw)
		} else {
			b.WriteString(escapeText(n.Text))
		}
		return
	case OtherNode:
		b.Write(n.raw)
		for _, c := range n.Children {
			c.write(b)
		}
		return
	case ElemNode:
	}
	qname := n.Local
	if n.Prefix != "" {
		qname = n.Prefix + ":" + n.Local
	}
	empty := len(n.Children) == 0
	if !n.dirty && n.raw != nil {
		switch {
		case n.selfClose && empty:
			b.Write(n.raw)
			return
		case n.selfClose:
			b.Write(bytes.TrimSuffix(n.raw, []byte("/>")))
			b.WriteByte('>')
		default:
			b.Write(n.raw)
		}
	} else {
		b.WriteByte('<')
		b.WriteString(qname)
		for _, a := range n.Attrs {
			b.WriteByte(' ')
			if a.Prefix != "" {
				b.WriteString(a.Prefix + ":")
			}
			b.WriteString(a.Local + `="` + escapeAttr(a.Value) + `"`)
		}
		if empty {
			b.WriteString("/>")
			return
		}
		b.WriteByte('>')
	}
	for _, c := range n.Children {
		c.write(b)
	}
	b.WriteString("</" + qname + ">")
}

func escapeText(s string) string { return escape(s, false) }

func escapeAttr(s string) string { return escape(s, true) }

func escape(s string, attr bool) string {
	var b strings.Builder
	for i := 0; i < len(s); i++ {
		switch c := s[i]; {
		case c == '&':
			b.WriteString("&amp;")
		case c == '<':
			b.WriteString("&lt;")
		case c == '>':
			b.WriteString("&gt;")
		case attr && c == '"':
			b.WriteString("&quot;")
		case attr && c == '\n':
			b.WriteString("&#10;")
		case attr && c == '\r':
			b.WriteString("&#13;")
		case attr && c == '\t':
			b.WriteString("&#9;")
		default:
			b.WriteByte(c)
		}
	}
	return b.String()
}
