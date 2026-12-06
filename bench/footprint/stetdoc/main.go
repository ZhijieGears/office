package main

import (
	"github.com/ZhijieGears/office/bench/adapt/stetdoc"
	"github.com/ZhijieGears/office/bench/footprint/measure"
)

func main() { measure.Run("接受修订", stetdoc.Prepare, stetdoc.Accept) }
