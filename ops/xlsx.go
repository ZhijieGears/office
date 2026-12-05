package ops

import (
	"bufio"
	"bytes"
	"encoding/xml"
	"errors"
	"io"
	"math"
	"strconv"
	"strings"
	"time"

	"github.com/ZhijieGears/office/gen"
)

type XlsxOptions struct {
	Sheets   []string
	First    int
	Count    int
	Formulas bool
	Styles   bool
}

func ReadXlsx(data []byte, l Limits, o XlsxOptions) gen.XlsxResult {
	res, err := readXlsx(data, l, o)
	if err != nil {
		return gen.XlsxResult{Valid: false, Problems: []gen.FileProblem{ProblemOf(err)}}
	}
	return res
}

type xlsxBook struct {
	p        *Package
	strings  []string
	formats  []xfFormat
	date1904 bool
}

type xfFormat struct {
	code string
	date dateKind
}

type dateKind uint8

const (
	notDate dateKind = iota
	dateOnly
	timeOnly
	dateTime
)

func readXlsx(data []byte, l Limits, o XlsxOptions) (gen.XlsxResult, error) {
	p, main, err := OpenKind(data, l, KindExcel)
	if err != nil {
		return gen.XlsxResult{}, err
	}
	wbBytes, err := p.Read(main)
	if err != nil {
		return gen.XlsxResult{}, err
	}
	wb, err := ParseXML(wbBytes)
	if err != nil {
		return gen.XlsxResult{}, err
	}
	rels, err := p.Rels(main)
	if err != nil {
		return gen.XlsxResult{}, err
	}
	relByID := map[string]Rel{}
	book := &xlsxBook{p: p}
	res := gen.XlsxResult{Valid: true, Problems: []gen.FileProblem{}, Sheets: []gen.Sheet{}, DefinedNames: []gen.DefinedName{}}
	for _, r := range rels {
		relByID[r.ID] = r
		switch r.Kind {
		case "sharedStrings":
			if book.strings, err = readSharedStrings(p, r.Part); err != nil {
				return res, err
			}
		case "styles":
			styles, formats, err := readStyles(p, r.Part, o.Styles)
			if err != nil {
				return res, err
			}
			book.formats = formats
			if o.Styles {
				res.Styles = styles
			}
		}
	}
	root := wb.Root()
	if v := root.Child(NsS, "workbookPr").Attr("", "date1904"); v == "1" || v == "true" {
		book.date1904 = true
	}
	res.Date1904 = gen.NewOptBool(book.date1904)
	var names []string
	for _, s := range root.Path(NsS, "sheets").Elems() {
		names = append(names, s.Attr("", "name"))
	}
	for _, d := range root.Path(NsS, "definedNames").Elems() {
		dn := gen.DefinedName{Name: d.Attr("", "name"), Value: d.AllText()}
		if v := d.Attr("", "localSheetId"); v != "" {
			if i, err := strconv.Atoi(v); err == nil && i >= 0 && i < len(names) {
				dn.Sheet = gen.NewOptString(names[i])
			}
		}
		if v := d.Attr("", "hidden"); v == "1" || v == "true" {
			dn.Hidden = gen.NewOptBool(true)
		}
		res.DefinedNames = append(res.DefinedNames, dn)
	}
	for _, s := range root.Path(NsS, "sheets").Elems() {
		name := s.Attr("", "name")
		if len(o.Sheets) > 0 && !contains(o.Sheets, name) {
			continue
		}
		sh := gen.Sheet{Name: name, State: gen.SheetStateVisible, Merged: []string{}, Rows: []gen.XlsxRow{}}
		switch s.Attr("", "state") {
		case "hidden":
			sh.State = gen.SheetStateHidden
		case "veryHidden":
			sh.State = gen.SheetStateVeryHidden
		}
		rel, ok := relByID[s.Attr(NsR, "id")]
		if !ok || rel.External || !p.Has(rel.Part) {
			return res, fileErr(ProblemMalformed, "sheet %s has no part", name)
		}
		switch rel.Kind {
		case "worksheet":
			sh.Kind = gen.NewOptSheetKind(gen.SheetKindWorksheet)
			if err := book.readSheet(rel.Part, &sh, o); err != nil {
				return res, err
			}
		case "chartsheet":
			sh.Kind = gen.NewOptSheetKind(gen.SheetKindChartsheet)
		case "xlMacrosheet", "xlIntlMacrosheet":
			sh.Kind = gen.NewOptSheetKind(gen.SheetKindMacrosheet)
		case "dialogsheet":
			sh.Kind = gen.NewOptSheetKind(gen.SheetKindDialogsheet)
		}
		res.Sheets = append(res.Sheets, sh)
	}
	return res, nil
}

func contains(list []string, s string) bool {
	for _, v := range list {
		if v == s {
			return true
		}
	}
	return false
}

func rawDecoder(r io.Reader) *xml.Decoder {
	d := xml.NewDecoder(r)
	d.Strict = true
	d.CharsetReader = func(_ string, r io.Reader) (io.Reader, error) { return r, nil }
	return d
}

func rawToken(d *xml.Decoder) (xml.Token, error) {
	t, err := d.RawToken()
	if err != nil {
		if errors.Is(err, io.EOF) {
			return nil, err
		}
		if fe := (*FileError)(nil); errors.As(err, &fe) {
			return nil, fe
		}
		return nil, fileErr(ProblemMalformed, "xml: %v", err)
	}
	if _, ok := t.(xml.Directive); ok {
		return nil, fileErr(ProblemDTD, "document type declaration")
	}
	return t, nil
}

func readSharedStrings(p *Package, part string) ([]string, error) {
	rc, err := p.Open(part)
	if err != nil {
		return nil, err
	}
	defer func() { _ = rc.Close() }()
	d := rawDecoder(bufio.NewReaderSize(rc, 64<<10))
	var out []string
	var cur strings.Builder
	inT, skip := false, 0
	for {
		tok, err := rawToken(d)
		if errors.Is(err, io.EOF) {
			return out, nil
		}
		if err != nil {
			return nil, err
		}
		switch t := tok.(type) {
		case xml.StartElement:
			switch {
			case skip > 0 || t.Name.Local == "rPh" || t.Name.Local == "extLst":
				skip++
			case t.Name.Local == "si":
				cur.Reset()
			case t.Name.Local == "t":
				inT = true
			}
		case xml.EndElement:
			switch {
			case skip > 0:
				skip--
			case t.Name.Local == "t":
				inT = false
			case t.Name.Local == "si":
				out = append(out, cur.String())
			}
		case xml.CharData:
			if inT && skip == 0 {
				cur.Write(t)
			}
		}
	}
}

func (b *xlsxBook) format(style int) xfFormat {
	if style >= 0 && style < len(b.formats) {
		return b.formats[style]
	}
	return xfFormat{code: "General"}
}

type sharedFormula struct {
	text     string
	row, col int
}

func (b *xlsxBook) readSheet(part string, sh *gen.Sheet, o XlsxOptions) error {
	rc, err := b.p.Open(part)
	if err != nil {
		return err
	}
	defer func() { _ = rc.Close() }()
	br := bufio.NewReaderSize(rc, 64<<10)
	d := rawDecoder(br)
	first := max(o.First, 1)
	last := math.MaxInt
	if o.Count > 0 {
		last = first + o.Count - 1
	}
	shared := map[string]sharedFormula{}
	var (
		row       *gen.XlsxRow
		cell      *gen.XlsxCell
		cellT     string
		cellS     int
		inV, inF  bool
		inIs      int
		fAttrs    []xml.Attr
		hasF      bool
		val, ftxt strings.Builder
		rowNum    int
		colNum    int
		skip      int
		keep      bool
	)
	for {
		tok, err := rawToken(d)
		if errors.Is(err, io.EOF) {
			return nil
		}
		if err != nil {
			return err
		}
		switch t := tok.(type) {
		case xml.StartElement:
			if skip > 0 || t.Name.Local == "extLst" || t.Name.Local == "AlternateContent" {
				skip++
				continue
			}
			switch t.Name.Local {
			case "dimension":
				sh.Dimension = optStr(attr(t, "ref"))
			case "col":
				if v := attr(t, "hidden"); v == "1" || v == "true" {
					lo, _ := strconv.Atoi(attr(t, "min"))
					hi, _ := strconv.Atoi(attr(t, "max"))
					if lo >= 1 && hi >= lo {
						sh.HiddenColumns = append(sh.HiddenColumns, colName(lo)+":"+colName(hi))
					}
				}
			case "row":
				if r, err := strconv.Atoi(attr(t, "r")); err == nil {
					rowNum = r
				} else {
					rowNum++
				}
				colNum = 0
				if rowNum > last {
					sh.More = true
					return b.mergedAfter(br, sh)
				}
				keep = rowNum >= first
				if keep {
					row = &gen.XlsxRow{Row: rowNum, Cells: []gen.XlsxCell{}}
					if v := attr(t, "hidden"); v == "1" || v == "true" {
						row.Hidden = gen.NewOptBool(true)
					}
				}
			case "c":
				ref := attr(t, "r")
				if c, r, ok := parseRef(ref); ok {
					colNum, rowNum = c, r
				} else {
					colNum++
					ref = colName(colNum) + strconv.Itoa(rowNum)
				}
				if !keep {
					cell = nil
					continue
				}
				cell = &gen.XlsxCell{Ref: ref}
				cellT = attr(t, "t")
				cellS, _ = strconv.Atoi(attr(t, "s"))
				val.Reset()
				ftxt.Reset()
				fAttrs, hasF = nil, false
			case "v":
				inV = cell != nil
			case "f":
				if cell != nil {
					inF, hasF = true, true
					fAttrs = append([]xml.Attr(nil), t.Attr...)
				}
			case "is":
				inIs++
			case "t":
				if inIs > 0 && cell != nil {
					inV = true
				}
			case "rPh":
				if inIs > 0 {
					skip++
				}
			case "mergeCell":
				sh.Merged = append(sh.Merged, attr(t, "ref"))
			}
		case xml.EndElement:
			if skip > 0 {
				skip--
				continue
			}
			switch t.Name.Local {
			case "v":
				inV = false
			case "t":
				if inIs > 0 {
					inV = false
				}
			case "is":
				inIs--
			case "f":
				inF = false
			case "c":
				if cell != nil {
					b.finishCell(cell, cellT, cellS, val.String(), ftxt.String(), hasF, fAttrs, shared, colNum, rowNum, o)
					if cell.Type != gen.XlsxCellTypeEmpty || cell.Formula.Set || (o.Styles && cellS != 0) {
						row.Cells = append(row.Cells, *cell)
					}
					cell = nil
				}
			case "row":
				if row != nil {
					sh.Rows = append(sh.Rows, *row)
					row = nil
				}
			}
		case xml.CharData:
			switch {
			case inV:
				val.Write(t)
			case inF:
				ftxt.Write(t)
			}
		}
	}
}

func attr(t xml.StartElement, local string) string {
	for _, a := range t.Attr {
		if a.Name.Local == local && a.Name.Space == "" {
			return a.Value
		}
	}
	return ""
}

func (b *xlsxBook) finishCell(c *gen.XlsxCell, t string, s int, v, f string, hasF bool, fa []xml.Attr, shared map[string]sharedFormula, col, row int, o XlsxOptions) {
	if o.Styles {
		c.Style = gen.NewOptInt(s)
	}
	hasV := v != "" || t == "inlineStr" || t == "str"
	switch t {
	case "s":
		if i, err := strconv.Atoi(v); err == nil && i >= 0 && i < len(b.strings) {
			c.Type, c.Value = gen.XlsxCellTypeString, gen.NewOptString(b.strings[i])
		} else {
			c.Type = gen.XlsxCellTypeEmpty
		}
	case "str", "inlineStr":
		c.Type, c.Value = gen.XlsxCellTypeString, gen.NewOptString(v)
	case "b":
		c.Type, c.Value = gen.XlsxCellTypeBoolean, gen.NewOptString(v)
	case "e":
		c.Type, c.Value = gen.XlsxCellTypeError, gen.NewOptString(v)
	case "d":
		c.Type, c.Value = gen.XlsxCellTypeString, gen.NewOptString(v)
		if len(v) >= 10 {
			c.Date = gen.NewOptString(strings.TrimSuffix(trimSeconds(v), "Z"))
		}
	default:
		if !hasV {
			c.Type = gen.XlsxCellTypeEmpty
			break
		}
		c.Type, c.Value = gen.XlsxCellTypeNumber, gen.NewOptString(v)
		if fm := b.format(s); fm.date != notDate {
			if d, ok := serialDate(v, b.date1904, fm.date); ok {
				c.Date = gen.NewOptString(d)
			}
		}
	}
	if !o.Formulas || !hasF {
		return
	}
	ft, si, ref := "", "", ""
	for _, a := range fa {
		switch a.Name.Local {
		case "t":
			ft = a.Value
		case "si":
			si = a.Value
		case "ref":
			ref = a.Value
		}
	}
	switch {
	case ft == "dataTable":
	case ft == "shared" && f != "" && ref != "":
		shared[si] = sharedFormula{text: f, row: row, col: col}
		c.Formula = gen.NewOptString(f)
	case ft == "shared" && f == "":
		if m, ok := shared[si]; ok {
			c.Formula = gen.NewOptString(ShiftFormula(m.text, row-m.row, col-m.col))
		}
	case f != "":
		c.Formula = gen.NewOptString(f)
	}
}

func trimSeconds(v string) string {
	if i := strings.IndexByte(v, '.'); i > 0 {
		return v[:i]
	}
	return v
}

// mergedAfter finds the merged ranges after the window without tokenizing the rest of the sheet: the
// mergeCells element follows sheetData (ISO/IEC 29500-1 18.3.1.99 CT_Worksheet), and a "<" that starts a tag
// cannot occur in character data, where it is always escaped.
func (b *xlsxBook) mergedAfter(r io.Reader, sh *gen.Sheet) error {
	const keep = 1024
	buf := make([]byte, 0, 64<<10+keep)
	chunk := make([]byte, 64<<10)
	for {
		n, err := r.Read(chunk)
		buf = append(buf, chunk[:n]...)
		eof := err == io.EOF
		if err != nil && !eof {
			return err
		}
		limit := len(buf)
		if !eof {
			limit = max(len(buf)-keep, 0)
		}
		done := 0
		for {
			i := bytes.Index(buf[done:], []byte("mergeCell"))
			if i < 0 || done+i >= limit {
				break
			}
			i += done
			done = i + len("mergeCell")
			if ref, ok := mergeCellRef(buf, i); ok {
				sh.Merged = append(sh.Merged, ref)
			}
		}
		if eof {
			return nil
		}
		buf = append(buf[:0], buf[max(done, limit):]...)
	}
}

func mergeCellRef(buf []byte, i int) (string, bool) {
	k := i - 1
	if k >= 0 && buf[k] == ':' {
		for k--; k >= 0 && isNameByte(buf[k]); k-- {
		}
	}
	end := i + len("mergeCell")
	if k < 0 || buf[k] != '<' || end >= len(buf) || buf[end] != ' ' && buf[end] != '\t' && buf[end] != '\n' && buf[end] != '\r' {
		return "", false
	}
	gt := bytes.IndexByte(buf[end:], '>')
	if gt < 0 {
		return "", false
	}
	tag := buf[end : end+gt]
	for _, q := range []string{`ref="`, `ref='`} {
		if j := bytes.Index(tag, []byte(q)); j >= 0 && (j == 0 || tag[j-1] == ' ' || tag[j-1] == '\t' || tag[j-1] == '\n' || tag[j-1] == '\r') {
			if e := bytes.IndexByte(tag[j+5:], q[4]); e >= 0 {
				return string(tag[j+5 : j+5+e]), true
			}
		}
	}
	return "", false
}

func isNameByte(c byte) bool {
	return c == ':' || c == '_' || c == '-' || c == '.' || c >= 'a' && c <= 'z' || c >= 'A' && c <= 'Z' || c >= '0' && c <= '9'
}

func colName(n int) string {
	var b []byte
	for n > 0 {
		n--
		b = append([]byte{byte('A' + n%26)}, b...)
		n /= 26
	}
	return string(b)
}

func parseRef(s string) (col, row int, ok bool) {
	i := 0
	for i < len(s) && s[i] >= 'A' && s[i] <= 'Z' {
		col = col*26 + int(s[i]-'A'+1)
		i++
	}
	if i == 0 || i > 3 || i == len(s) {
		return 0, 0, false
	}
	r, err := strconv.Atoi(s[i:])
	if err != nil || r < 1 {
		return 0, 0, false
	}
	return col, r, true
}

// serialDate turns a serial date into ISO 8601. The 1900 system counts 1900-01-01 as 1 and keeps the
// nonexistent 1900-02-29 as 60, as Lotus 1-2-3 did (ISO/IEC 29500-1 18.17.4.1); the 1904 system counts
// 1904-01-01 as 0.
func serialDate(v string, date1904 bool, k dateKind) (string, bool) {
	f, err := strconv.ParseFloat(v, 64)
	if err != nil || f < 0 || f >= 2958466 {
		return "", false
	}
	secs := int64(math.Round(f * 86400))
	days, rem := secs/86400, secs%86400
	var base time.Time
	switch {
	case date1904:
		base = time.Date(1904, 1, 1, 0, 0, 0, 0, time.UTC)
	case days < 61:
		base = time.Date(1899, 12, 31, 0, 0, 0, 0, time.UTC)
		if days == 60 {
			return "", false
		}
	default:
		base = time.Date(1899, 12, 30, 0, 0, 0, 0, time.UTC)
	}
	t := base.AddDate(0, 0, int(days)).Add(time.Duration(rem) * time.Second)
	switch {
	case k == timeOnly && days == 0:
		return t.Format("15:04:05"), true
	case k == dateOnly && rem == 0:
		return t.Format("2006-01-02"), true
	default:
		return t.Format("2006-01-02T15:04:05"), true
	}
}

// classifyFormat tells date and time formats: the built-in ones (ISO/IEC 29500-1 18.8.30 ids 14 to 22 and 45 to
// 47), and format codes with date or time letters outside quoted text, escapes and brackets other than elapsed
// time ([h], [mm], [ss]).
func classifyFormat(id int, code string) dateKind {
	switch {
	case id >= 14 && id <= 17:
		return dateOnly
	case id >= 18 && id <= 21, id >= 45 && id <= 47:
		return timeOnly
	case id == 22:
		return dateTime
	case id < 164:
		return notDate
	}
	var date, tm, month bool
	for i := 0; i < len(code); i++ {
		c := code[i]
		switch c {
		case '"':
			for i++; i < len(code) && code[i] != '"'; i++ {
			}
		case '\\', '_', '*':
			i++
		case '[':
			j := strings.IndexByte(code[i:], ']')
			if j < 0 {
				return notDate
			}
			inner := strings.ToLower(code[i+1 : i+j])
			if inner != "" && strings.Trim(inner, "hms") == "" {
				tm = true
			}
			i += j
		case ';':
			return kindOf3(date, tm, month)
		case 'G', 'g':
			if strings.HasPrefix(strings.ToLower(code[i:]), "general") {
				i += 6
			}
		case 'E', 'e':
			if i+1 < len(code) && (code[i+1] == '+' || code[i+1] == '-') {
				i++
			} else {
				date = true
			}
		case 'D', 'd', 'Y', 'y':
			date = true
		case 'H', 'h', 'S', 's':
			tm = true
		case 'M', 'm':
			month = true
		}
	}
	return kindOf3(date, tm, month)
}

func kindOf3(date, tm, month bool) dateKind {
	switch {
	case date && tm:
		return dateTime
	case date:
		return dateOnly
	case tm:
		return timeOnly
	case month:
		return dateOnly
	}
	return notDate
}
