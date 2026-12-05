package main

import (
	"os"

	gearkit "github.com/ZhijieGears/gearkit/go"

	"github.com/ZhijieGears/office"
)

var version = "dev"

func main() {
	os.Exit(gearkit.Main(gearkit.Gear{
		Name: "office", Version: version, Manifest: office.Manifest, Open: office.Open,
	}, os.Args[1:], os.Stdout, os.Stderr))
}
