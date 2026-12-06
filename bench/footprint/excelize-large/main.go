package main

import (
	"github.com/ZhijieGears/office/bench/adapt/excelize"
	"github.com/ZhijieGears/office/bench/footprint/measure"
)

func main() { measure.Run("xlsx 大文件流式读", excelize.Prepare, excelize.ReadXlsx) }
