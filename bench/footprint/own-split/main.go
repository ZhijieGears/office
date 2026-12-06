package main

import (
	"github.com/ZhijieGears/office/bench/adapt/own"
	"github.com/ZhijieGears/office/bench/footprint/measure"
)

func main() { measure.Run("docx 拆分", own.PrepareSplit, own.Split) }
