package main

import (
	"github.com/ZhijieGears/devkit/go/bench"

	"github.com/ZhijieGears/office/bench/footprint/cases"
	"github.com/ZhijieGears/office/bench/vsdxgo"
)

func main() {
	bench.Footprint(cases.Read("read-vsdx.json"), func(c cases.Case) { vsdxgo.ReadVsdx(c.Case) })
}
