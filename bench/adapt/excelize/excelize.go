package excelize

import (
	"archive/zip"
	"bytes"
	"encoding/base64"
	"encoding/json"
	"errors"
	"strconv"
	"strings"

	"github.com/xuri/excelize/v2"
)

type cell struct {
	Ref     string `json:"ref"`
	Type    string `json:"type"`
	Value   string `json:"value,omitempty"`
	Formula string `json:"formula,omitempty"`
	Date    string `json:"date,omitempty"`
}

type row struct {
	Row    int    `json:"row"`
	Hidden bool   `json:"hidden,omitempty"`
	Cells  []cell `json:"cells"`
}

type sheet struct {
	Name          string   `json:"name"`
	State         string   `json:"state"`
	Kind          string   `json:"kind"`
	Dimension     string   `json:"dimension,omitempty"`
	Merged        []string `json:"merged"`
	HiddenColumns []string `json:"hidden_columns,omitempty"`
	Rows          []row    `json:"rows"`
	More          bool     `json:"more"`
}

type definedName struct {
	Name   string `json:"name"`
	Sheet  string `json:"sheet,omitempty"`
	Hidden bool   `json:"hidden,omitempty"`
	Value  string `json:"value"`
}

type result struct {
	Valid        bool          `json:"valid"`
	Problems     []string      `json:"problems"`
	Date1904     bool          `json:"date1904"`
	Sheets       []sheet       `json:"sheets"`
	DefinedNames []definedName `json:"defined_names"`
}

func invalid(p string) map[string]any { return map[string]any{"valid": false, "problems": []string{p}} }

// unpackedBytes is the Gear's default limit on the unpacked parts (contract/openapi.yaml info.description),
// given to excelize v2.11.1 as UnzipSizeLimit so both refuse the same declared sizes.
const unpackedBytes = 256 << 20

func problemOf(err error) string {
	switch {
	case errors.Is(err, zip.ErrFormat):
		return "not_package"
	case errors.Is(err, excelize.ErrWorkbookFileFormat):
		return "legacy"
	case strings.Contains(err.Error(), "unzip size exceeds"):
		return "too_large"
	case strings.Contains(err.Error(), "expected element type <workbook>"):
		return "kind"
	}
	return "malformed"
}

type input struct {
	file         string
	first, count int
	formulas     bool
	only         map[string]bool
}

// Prepare takes the file and the reading options out of a case, outside the timing.
func Prepare(c map[string]any) any {
	in := input{first: 1, formulas: true}
	in.file, _ = c["input"].(string)
	params, _ := c["params"].(map[string]any)
	if v, ok := params["formulas"].(bool); ok {
		in.formulas = v
	}
	if w, ok := params["rows"].(map[string]any); ok {
		if v, ok := w["first"].(json.Number); ok {
			n, _ := v.Int64()
			in.first = int(n)
		}
		if v, ok := w["count"].(json.Number); ok {
			n, _ := v.Int64()
			in.count = int(n)
		}
	}
	if l, ok := params["sheets"].([]any); ok {
		in.only = map[string]bool{}
		for _, s := range l {
			n, _ := s.(string)
			in.only[n] = true
		}
	}
	return in
}

// ReadXlsx reads a case's workbook with excelize v2.11.1 into the contract's result: what excelize gives through
// its API (GetSheetList, GetSheetVisible, Rows, GetCellType, GetCellFormula, GetMergeCells, GetRowVisible,
// GetColVisible, GetDefinedName, GetWorkbookProps); its errors become not_package or malformed.
func ReadXlsx(prepared any) any {
	in := prepared.(input)
	data, err := base64.StdEncoding.DecodeString(in.file)
	if err != nil {
		return invalid("not_package")
	}
	f, err := excelize.OpenReader(bytes.NewReader(data), excelize.Options{UnzipSizeLimit: unpackedBytes})
	if err != nil {
		return invalid(problemOf(err))
	}
	defer func() { _ = f.Close() }()
	first, count, formulas, only := in.first, in.count, in.formulas, in.only
	props, err := f.GetWorkbookProps()
	if err != nil {
		return invalid("malformed")
	}
	res := result{Valid: true, Problems: []string{}, Sheets: []sheet{}, DefinedNames: []definedName{}}
	if props.Date1904 != nil {
		res.Date1904 = *props.Date1904
	}
	for _, name := range f.GetSheetList() {
		if only != nil && !only[name] {
			continue
		}
		sh, err := readSheet(f, name, first, count, formulas, res.Date1904)
		if err != nil {
			return invalid("malformed")
		}
		res.Sheets = append(res.Sheets, sh)
	}
	for _, d := range f.GetDefinedName() {
		dn := definedName{Name: d.Name, Value: d.RefersTo}
		if d.Scope != "Workbook" {
			dn.Sheet = d.Scope
		}
		res.DefinedNames = append(res.DefinedNames, dn)
	}
	return res
}

func readSheet(f *excelize.File, name string, first, count int, formulas, date1904 bool) (sheet, error) {
	sh := sheet{Name: name, State: "visible", Kind: "worksheet", Merged: []string{}, Rows: []row{}}
	if v, err := f.GetSheetVisible(name); err != nil {
		return sh, err
	} else if !v {
		sh.State = "hidden"
	}
	merged, err := f.GetMergeCells(name, true)
	if err != nil {
		if strings.Contains(err.Error(), "is not a worksheet") {
			sh.Kind = "chartsheet"
			return sh, nil
		}
		return sh, err
	}
	if d, err := f.GetSheetDimension(name); err == nil && strings.Contains(d, ":") {
		sh.Dimension = d
	}
	for _, m := range merged {
		sh.Merged = append(sh.Merged, m.GetStartAxis()+":"+m.GetEndAxis())
	}
	rows, err := f.Rows(name)
	if err != nil {
		return sh, err
	}
	defer func() { _ = rows.Close() }()
	maxCol := 0
	if sh.Dimension != "" {
		_, last, _ := strings.Cut(sh.Dimension, ":")
		maxCol, _, _ = excelize.CellNameToCoordinates(last)
	}
	for n := 1; rows.Next(); n++ {
		if count > 0 && n >= first+count {
			sh.More = true
			break
		}
		values, err := rows.Columns(excelize.Options{RawCellValue: true})
		if err != nil {
			return sh, err
		}
		maxCol = max(maxCol, len(values))
		if n < first {
			continue
		}
		r := row{Row: n, Cells: []cell{}}
		if v, err := f.GetRowVisible(name, n); err == nil && !v {
			r.Hidden = true
		}
		for i, v := range values {
			ref, _ := excelize.CoordinatesToCellName(i+1, n)
			t, _ := f.GetCellType(name, ref)
			fm := ""
			if formulas {
				fm, _ = f.GetCellFormula(name, ref)
			}
			if v == "" && fm == "" {
				continue
			}
			c := cell{Ref: ref, Type: typeOf(t, v), Value: v, Formula: fm}
			if c.Type == "number" {
				c.Date = dateOf(f, name, ref, v, date1904)
			}
			r.Cells = append(r.Cells, c)
		}
		if len(r.Cells) > 0 || r.Hidden {
			sh.Rows = append(sh.Rows, r)
		}
	}
	start := 0
	for i := 1; i <= maxCol+1; i++ {
		hidden := false
		if i <= maxCol {
			col, _ := excelize.ColumnNumberToName(i)
			v, err := f.GetColVisible(name, col)
			hidden = err == nil && !v
		}
		switch {
		case hidden && start == 0:
			start = i
		case !hidden && start != 0:
			a, _ := excelize.ColumnNumberToName(start)
			b, _ := excelize.ColumnNumberToName(i - 1)
			sh.HiddenColumns = append(sh.HiddenColumns, a+":"+b)
			start = 0
		}
	}
	return sh, nil
}

// dateOf gives the date of a number whose format is a date or time format: the built-in ids of ECMA-376 Part 1,
// 18.8.30 (14 to 22, 45 to 47) or a custom code with y, d, h or s outside quotes, through excelize v2.11.1's
// GetCellStyle, GetStyle and ExcelDateToTime.
func dateOf(f *excelize.File, sheet, ref, v string, date1904 bool) string {
	id, err := f.GetCellStyle(sheet, ref)
	if err != nil {
		return ""
	}
	st, err := f.GetStyle(id)
	if err != nil {
		return ""
	}
	date, tm := false, false
	switch n := st.NumFmt; {
	case n >= 14 && n <= 17:
		date = true
	case n >= 18 && n <= 21, n >= 45 && n <= 47:
		tm = true
	case n == 22:
		date, tm = true, true
	case st.CustomNumFmt != nil:
		code, quoted := *st.CustomNumFmt, false
		for _, r := range code {
			switch {
			case r == '"':
				quoted = !quoted
			case quoted:
			case strings.ContainsRune("yYdD", r):
				date = true
			case strings.ContainsRune("hHsS", r):
				tm = true
			}
		}
	}
	if !date && !tm {
		return ""
	}
	x, err := strconv.ParseFloat(v, 64)
	if err != nil {
		return ""
	}
	t, err := excelize.ExcelDateToTime(x, date1904)
	if err != nil {
		return ""
	}
	switch {
	case tm && !date && x < 1:
		return t.Format("15:04:05")
	case date && !tm && x == float64(int64(x)):
		return t.Format("2006-01-02")
	}
	return t.Format("2006-01-02T15:04:05")
}

func typeOf(t excelize.CellType, v string) string {
	switch t {
	case excelize.CellTypeBool:
		return "boolean"
	case excelize.CellTypeError:
		return "error"
	case excelize.CellTypeSharedString, excelize.CellTypeInlineString, excelize.CellTypeFormula:
		if _, err := strconv.ParseFloat(strings.TrimSpace(v), 64); err == nil && t == excelize.CellTypeFormula {
			return "number"
		}
		return "string"
	case excelize.CellTypeNumber, excelize.CellTypeDate, excelize.CellTypeUnset:
		return "number"
	}
	return "string"
}
