package main

import (
	"github.com/ZhijieGears/devkit/go/bench"

	"github.com/ZhijieGears/office/bench/footprint/cases"
	"github.com/ZhijieGears/office/bench/own"
)

var run = map[string]func(map[string]any) any{
	"read-docx.json":        own.ReadDocx,
	"read-xlsx.json":        own.ReadXlsx,
	"read-pptx.json":        own.ReadPptx,
	"read-vsdx.json":        own.ReadVsdx,
	"accept-revisions.json": own.Accept,
	"compose-docx.json":     own.Compose,
	"split-docx.json":       own.Split,
	"sanitize.json":         own.Sanitize,
	"remove-hidden.json":    own.RemoveHidden,
}

func main() {
	files := make([]string, 0, len(run))
	for f := range run {
		files = append(files, f)
	}
	bench.Footprint(cases.Read(files...), func(c cases.Case) { run[c.File](c.Case) })
}
