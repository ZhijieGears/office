// Command make writes tests/cases/*.json: go run ./tests/make <dir> writes cases/<file> under dir (go run
// ./tests/make tests from the repository root to update them).
//
// Every file is built part by part in opc.go with the content each case expects, so the expected results come from
// what was written into the file, never from a reader (launchpad docs/platform/gears.md section 2.4): every case is
// source reference. A file an operation writes is expected as what it holds: the sorted part names of the package
// and what the matching read operation gives for it (described); the Go test reads the file it gets the same way.
package main

import (
	"bytes"
	"cmp"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"os"
	"path"
	"slices"
)

type m = map[string]any

func b64(b []byte) string { return base64.StdEncoding.EncodeToString(b) }

func main() {
	if len(os.Args) != 2 {
		fmt.Fprintln(os.Stderr, "usage: go run ./tests/make <dir>")
		os.Exit(2)
	}
	root, err := os.OpenRoot(os.Args[1])
	if err == nil {
		err = root.MkdirAll("cases", 0o750)
	}
	if err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
	for name, f := range map[string]m{
		"read-docx.json":        file("readDocx", readDocx()),
		"read-xlsx.json":        file("readXlsx", readXlsx()),
		"read-pptx.json":        file("readPptx", readPptx()),
		"read-vsdx.json":        file("readVsdx", readVsdx()),
		"accept-revisions.json": file("acceptRevisions", acceptCases()),
		"compose-docx.json":     file("composeDocx", composeCases()),
		"split-docx.json":       file("splitDocx", splitCases()),
		"sanitize.json":         file("sanitize", sanitizeCases()),
		"remove-hidden.json":    file("removeHidden", hiddenCases()),
	} {
		var b bytes.Buffer
		e := json.NewEncoder(&b)
		e.SetEscapeHTML(false)
		e.SetIndent("", " ")
		if err := e.Encode(f); err != nil {
			fmt.Fprintln(os.Stderr, err)
			os.Exit(1)
		}
		if err := root.WriteFile(path.Join("cases", name), b.Bytes(), 0o600); err != nil {
			fmt.Fprintln(os.Stderr, err)
			os.Exit(1)
		}
	}
}

func file(operation string, cases []m) m {
	for _, c := range cases {
		c["source"] = "reference"
	}
	return m{"operation": operation, "note": "Files built by tests/make; each case expects what was written into it.", "cases": cases}
}

// with is c with the fields of each of more added.
func with(c m, more ...m) m {
	for _, x := range more {
		for k, v := range x {
			c[k] = v
		}
	}
	return c
}

func para(text string) m { return paraStyle(text, "Normal") }

func paraStyle(text, style string) m { return m{"type": "paragraph", "text": text, "style": style} }

func table(rows ...[]m) m {
	out := make([]m, len(rows))
	for i, cells := range rows {
		out[i] = m{"cells": cells}
	}
	return m{"type": "table", "rows": out}
}

func cell(blocks ...m) m { return m{"blocks": orEmpty(blocks), "col_span": 1} }

func orEmpty[T any](s []T) []T {
	if s == nil {
		return []T{}
	}
	return s
}

func docxResult(body []m, more ...m) m {
	return with(m{"valid": true, "problems": []any{}, "body": body, "headers": []any{}, "footers": []any{}, "footnotes": []any{},
		"endnotes": []any{}, "comments": []any{}, "revisions": []any{}, "images": []any{}}, more...)
}

func invalid(problem string) m { return m{"valid": false, "problems": []any{problem}} }

func img(part string, data []byte, withData bool) m {
	d := m{"part": part, "content_type": "image/png", "size": len(data), "sha256": sha(data)}
	if withData {
		d["data"] = b64(data)
	}
	return d
}

func xc(ref, typ, value string, more ...m) m {
	d := m{"ref": ref, "type": typ}
	if value != "" {
		d["value"] = value
	}
	return with(d, more...)
}

func partsOf(data []byte, minus []string, plus ...string) []string {
	var names []string
	for _, e := range entries(data) {
		names = append(names, "/"+e.name)
	}
	for _, n := range minus {
		i := slices.Index(names, n)
		if i < 0 {
			panic("no part " + n)
		}
		names = slices.Delete(names, i, i+1)
	}
	for _, n := range plus {
		if !slices.Contains(names, n) {
			names = append(names, n)
		}
	}
	slices.Sort(names)
	return names
}

func described(parts []string, read m) m { return m{"parts": parts, "read": read} }

type removal struct {
	part, kind string
	count      int
}

// removed lists the removals in the order the Gear lists them: by part, then kind.
func removed(items ...removal) []m {
	slices.SortFunc(items, func(a, b removal) int {
		return cmp.Or(cmp.Compare(a.part, b.part), cmp.Compare(a.kind, b.kind), cmp.Compare(a.count, b.count))
	})
	out := make([]m, len(items))
	for i, r := range items {
		out[i] = m{"kind": r.kind, "part": r.part, "count": r.count}
	}
	return out
}
