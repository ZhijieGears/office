package main

import (
	"github.com/ZhijieGears/office/bench/adapt/vsdxgo"
	"github.com/ZhijieGears/office/bench/footprint/measure"
)

func main() { measure.Run("vsdx 读取", vsdxgo.Prepare, vsdxgo.ReadVsdx) }
