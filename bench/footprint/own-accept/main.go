package main

import (
	"github.com/ZhijieGears/office/bench/adapt/own"
	"github.com/ZhijieGears/office/bench/footprint/measure"
)

func main() { measure.Run("接受修订", own.PrepareFiles, own.Accept) }
