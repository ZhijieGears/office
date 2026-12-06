package main

import (
	"github.com/ZhijieGears/office/bench/adapt/excelize"
	"github.com/ZhijieGears/office/bench/footprint/measure"
)

func main() { measure.Run("xlsx 读取", excelize.Prepare, excelize.ReadXlsx) }
