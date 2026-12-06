package main

import (
	"github.com/ZhijieGears/office/bench/adapt/own"
	"github.com/ZhijieGears/office/bench/footprint/measure"
)

func main() { measure.Run("清除隐藏信息", own.PrepareRemoveHidden, own.RemoveHidden) }
