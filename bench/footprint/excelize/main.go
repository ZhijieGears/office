package main

import (
	"github.com/ZhijieGears/devkit/go/bench"

	"github.com/ZhijieGears/office/bench/excelize"
	"github.com/ZhijieGears/office/bench/footprint/cases"
)

func main() {
	bench.Footprint(cases.Read("read-xlsx.json"), func(c cases.Case) { excelize.ReadXlsx(c.Case) })
}
