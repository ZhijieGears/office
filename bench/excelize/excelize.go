package excelize

import (
	"bytes"
	"encoding/base64"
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

// ReadXlsx reads a case's workbook with excelize v2.11.1 into the contract's result: what excelize gives through
// its API (GetSheetList, GetSheetVisible, Rows, GetCellType, GetCellFormula, GetMergeCells, GetRowVisible,
// GetColVisible, GetDefinedName, GetWorkbookProps); its errors become not_package or malformed.
func ReadXlsx(c map[string]any) any {
	in, _ := c["input"].(string)
	data, err := base64.StdEncoding.DecodeString(in)
	if err != nil {
		return invalid("not_package")
	}
	f, err := excelize.OpenReader(bytes.NewReader(data))
	if err != nil {
		if errors.Is(err, excelize.ErrWorkbookFileFormat) {
			return invalid("not_package")
		}
		return invalid("malformed")
	}
	defer func() { _ = f.Close() }()
	params, _ := c["params"].(map[string]any)
	formulas := true
	if v, ok := params["formulas"].(bool); ok {
		formulas = v
	}
	first, count := 1, 0
	if w, ok := params["rows"].(map[string]any); ok {
		if v, ok := w["first"].(float64); ok {
			first = int(v)
		}
		if v, ok := w["count"].(float64); ok {
			count = int(v)
		}
	}
	var only map[string]bool
	if l, ok := params["sheets"].([]any); ok {
		only = map[string]bool{}
		for _, s := range l {
			n, _ := s.(string)
			only[n] = true
		}
	}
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
		sh, err := readSheet(f, name, first, count, formulas)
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

func readSheet(f *excelize.File, name string, first, count int, formulas bool) (sheet, error) {
	sh := sheet{Name: name, State: "visible", Kind: "worksheet", Merged: []string{}, Rows: []row{}}
	if v, err := f.GetSheetVisible(name); err != nil {
		return sh, err
	} else if !v {
		sh.State = "hidden"
	}
	merged, err := f.GetMergeCells(name, true)
	if err != nil {
		return sh, err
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
			r.Cells = append(r.Cells, cell{Ref: ref, Type: typeOf(t, v), Value: v, Formula: fm})
		}
		if len(r.Cells) > 0 || r.Hidden {
			sh.Rows = append(sh.Rows, r)
		}
	}
	for i := 1; i <= maxCol; i++ {
		col, _ := excelize.ColumnNumberToName(i)
		if v, err := f.GetColVisible(name, col); err == nil && !v {
			sh.HiddenColumns = append(sh.HiddenColumns, col+":"+col)
		}
	}
	return sh, nil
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
