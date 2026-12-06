package cases

import (
	"archive/zip"
	"bytes"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"strconv"
	"strings"
	"sync"

	"github.com/ZhijieGears/office/internal/casejson"
)

const (
	largeRows   = 20000
	largeCols   = 5
	largeWindow = 100
)

var largeXlsx = sync.OnceValue(func() []map[string]any {
	file := base64.StdEncoding.EncodeToString(largeWorkbook())
	return []map[string]any{
		largeCase("the whole sheet", file, nil, 1, largeRows, false),
		largeCase("the first rows of the sheet", file, map[string]any{"rows": map[string]any{"first": 1, "count": largeWindow}}, 1, largeWindow, true),
	}
})

func largeValue(r, c int) string { return strconv.Itoa(r*largeCols + c) }

func largeWorkbook() []byte {
	var sheet strings.Builder
	sheet.WriteString(`<?xml version="1.0" encoding="UTF-8" standalone="yes"?>` + "\n" +
		`<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">` +
		fmt.Sprintf(`<dimension ref="A1:%c%d"/><sheetData>`, 'A'+largeCols-1, largeRows))
	for r := 1; r <= largeRows; r++ {
		fmt.Fprintf(&sheet, `<row r="%d">`, r)
		for c := range largeCols {
			fmt.Fprintf(&sheet, `<c r="%c%d"><v>%s</v></c>`, 'A'+c, r, largeValue(r, c))
		}
		sheet.WriteString(`</row>`)
	}
	fmt.Fprintf(&sheet, `</sheetData><mergeCells count="1"><mergeCell ref="A%d:B%d"/></mergeCells></worksheet>`, largeRows, largeRows)
	parts := []struct{ name, body string }{
		{"[Content_Types].xml", `<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/></Types>`},
		{"_rels/.rels", `<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="r1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>`},
		{"xl/workbook.xml", `<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Big" sheetId="1" r:id="s1"/></sheets></workbook>`},
		{"xl/_rels/workbook.xml.rels", `<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="s1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>`},
		{"xl/worksheets/sheet1.xml", sheet.String()},
	}
	var b bytes.Buffer
	z := zip.NewWriter(&b)
	for _, p := range parts {
		w, err := z.Create(p.name)
		if err != nil {
			panic(err)
		}
		if _, err := w.Write([]byte(p.body)); err != nil {
			panic(err)
		}
	}
	if err := z.Close(); err != nil {
		panic(err)
	}
	return b.Bytes()
}

func largeCase(note, file string, params map[string]any, first, last int, more bool) map[string]any {
	rows := make([]any, 0, last-first+1)
	for r := first; r <= last; r++ {
		cells := make([]any, largeCols)
		for c := range largeCols {
			cells[c] = map[string]any{"ref": fmt.Sprintf("%c%d", 'A'+c, r), "type": "number", "value": largeValue(r, c)}
		}
		rows = append(rows, map[string]any{"row": r, "cells": cells})
	}
	sheet := map[string]any{
		"name": "Big", "state": "visible", "kind": "worksheet", "dimension": fmt.Sprintf("A1:%c%d", 'A'+largeCols-1, largeRows),
		"merged": []any{fmt.Sprintf("A%d:B%d", largeRows, largeRows)}, "rows": rows, "more": more,
	}
	if params == nil {
		params = map[string]any{}
	}
	c := map[string]any{
		"note": note, "source": "reference", "input": file, "params": params, "valid": true, "problems": []any{}, "date1904": false,
		"sheets": []any{sheet}, "defined_names": []any{},
	}
	b, err := json.Marshal(c)
	if err != nil {
		panic(err)
	}
	var out map[string]any
	if err := casejson.Decode(b, &out); err != nil {
		panic(err)
	}
	return out
}
