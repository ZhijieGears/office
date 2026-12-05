package ops

import (
	"strconv"

	"github.com/ZhijieGears/office/gen"
)

func readStyles(p *Package, part string, full bool) ([]gen.CellStyle, []xfFormat, error) {
	b, err := p.Read(part)
	if err != nil {
		return nil, nil, err
	}
	doc, err := ParseXML(b)
	if err != nil {
		return nil, nil, err
	}
	root := doc.Root()
	codes := map[int]string{}
	for _, n := range root.Path(NsS, "numFmts").Elems() {
		if id, err := strconv.Atoi(n.Attr("", "numFmtId")); err == nil {
			codes[id] = n.Attr("", "formatCode")
		}
	}
	var fonts []gen.Font
	var fills []gen.OptColor
	if full {
		for _, f := range root.Path(NsS, "fonts").Elems() {
			fonts = append(fonts, fontOf(f))
		}
		for _, f := range root.Path(NsS, "fills").Elems() {
			pf := f.Child(NsS, "patternFill")
			if pf != nil && pf.Attr("", "patternType") != "" && pf.Attr("", "patternType") != "none" {
				if c, ok := colorOf(pf.Child(NsS, "fgColor")); ok {
					fills = append(fills, gen.NewOptColor(c))
					continue
				}
			}
			fills = append(fills, gen.OptColor{})
		}
	}
	var styles []gen.CellStyle
	var formats []xfFormat
	for _, xf := range root.Path(NsS, "cellXfs").Elems() {
		id, _ := strconv.Atoi(xf.Attr("", "numFmtId"))
		code, ok := codes[id]
		if !ok {
			code = builtinFormat(id)
		}
		formats = append(formats, xfFormat{code: code, date: classifyFormat(id, code)})
		if !full {
			continue
		}
		s := gen.CellStyle{NumberFormat: code}
		if i, err := strconv.Atoi(xf.Attr("", "fontId")); err == nil && i >= 0 && i < len(fonts) {
			s.Font = gen.NewOptFont(fonts[i])
		}
		if i, err := strconv.Atoi(xf.Attr("", "fillId")); err == nil && i >= 0 && i < len(fills) {
			s.Fill = fills[i]
		}
		if a := xf.Child(NsS, "alignment"); a != nil {
			s.Horizontal = optStr(a.Attr("", "horizontal"))
			s.Vertical = optStr(a.Attr("", "vertical"))
			if v := a.Attr("", "wrapText"); v == "1" || v == "true" {
				s.Wrap = gen.NewOptBool(true)
			}
		}
		styles = append(styles, s)
	}
	if full && styles == nil {
		styles = []gen.CellStyle{}
	}
	return styles, formats, nil
}

func fontOf(f *Node) gen.Font {
	var out gen.Font
	if v, ok := f.Val(NsS, "name"); ok {
		out.Name = optStr(v)
	}
	if v, ok := f.Val(NsS, "sz"); ok {
		out.Size = optStr(v)
	}
	if f.On(NsS, "b") {
		out.Bold = gen.NewOptBool(true)
	}
	if f.On(NsS, "i") {
		out.Italic = gen.NewOptBool(true)
	}
	if f.On(NsS, "strike") {
		out.Strike = gen.NewOptBool(true)
	}
	if v, ok := f.Val(NsS, "u"); ok && v != "none" {
		if v == "" {
			v = "single"
		}
		out.Underline = gen.NewOptString(v)
	}
	if c, ok := colorOf(f.Child(NsS, "color")); ok {
		out.Color = gen.NewOptColor(c)
	}
	return out
}

func colorOf(n *Node) (gen.Color, bool) {
	if n == nil {
		return gen.Color{}, false
	}
	var c gen.Color
	set := false
	if v := n.Attr("", "rgb"); v != "" {
		c.Rgb, set = gen.NewOptString(v), true
	}
	if v, err := strconv.Atoi(n.Attr("", "theme")); err == nil {
		c.Theme, set = gen.NewOptInt(v), true
	}
	if v, err := strconv.Atoi(n.Attr("", "indexed")); err == nil {
		c.Indexed, set = gen.NewOptInt(v), true
	}
	if v := n.Attr("", "tint"); v != "" {
		c.Tint = gen.NewOptString(v)
	}
	return c, set
}

// builtinFormat gives the format code of a built-in number format (ISO/IEC 29500-1 18.8.30, the en-US codes).
func builtinFormat(id int) string {
	switch id {
	case 1:
		return "0"
	case 2:
		return "0.00"
	case 3:
		return "#,##0"
	case 4:
		return "#,##0.00"
	case 9:
		return "0%"
	case 10:
		return "0.00%"
	case 11:
		return "0.00E+00"
	case 12:
		return "# ?/?"
	case 13:
		return "# ??/??"
	case 14:
		return "mm-dd-yy"
	case 15:
		return "d-mmm-yy"
	case 16:
		return "d-mmm"
	case 17:
		return "mmm-yy"
	case 18:
		return "h:mm AM/PM"
	case 19:
		return "h:mm:ss AM/PM"
	case 20:
		return "h:mm"
	case 21:
		return "h:mm:ss"
	case 22:
		return "m/d/yy h:mm"
	case 37:
		return "#,##0 ;(#,##0)"
	case 38:
		return "#,##0 ;[Red](#,##0)"
	case 39:
		return "#,##0.00;(#,##0.00)"
	case 40:
		return "#,##0.00;[Red](#,##0.00)"
	case 45:
		return "mm:ss"
	case 46:
		return "[h]:mm:ss"
	case 47:
		return "mmss.0"
	case 48:
		return "##0.0E+0"
	case 49:
		return "@"
	}
	return "General"
}
