// Command oletools writes Office files and this Gear's sanitized output of them into the directory given as the
// first argument (<n>-in.<ext> and <n>-out.<ext>), for native/oletools_check.py, which runs oletools 0.60.2's
// oleid, olevba and msodde on them as the 消毒 reference (candidates.yaml). With more arguments it sanitizes those
// files (with the default params); without, the valid cases of tests/cases/sanitize.json.
package main

import (
	"encoding/base64"
	"fmt"
	"os"
	"path/filepath"
	"strings"

	"github.com/ZhijieGears/office/bench/adapt/own"
	"github.com/ZhijieGears/office/bench/cases"
)

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: oletools <dir> [file...]")
		os.Exit(2)
	}
	dir := os.Args[1]
	var inputs []map[string]any
	if files := os.Args[2:]; len(files) > 0 {
		for _, f := range files {
			b, err := os.ReadFile(f)
			if err != nil {
				fail(err)
			}
			inputs = append(inputs, map[string]any{
				"input":     base64.StdEncoding.EncodeToString(b),
				"params":    map[string]any{},
				"extension": strings.TrimPrefix(filepath.Ext(f), "."),
			})
		}
	} else {
		src, err := cases.Of("消毒")
		if err != nil {
			fail(err)
		}
		all, _, err := src.Read("消毒", "..")
		if err != nil {
			fail(err)
		}
		for _, c := range all {
			if valid, _ := c["valid"].(bool); valid {
				inputs = append(inputs, c)
			}
		}
	}
	for i, c := range inputs {
		ext, _ := c["extension"].(string)
		in, _ := c["input"].(string)
		write(dir, fmt.Sprintf("%02d-in.%s", i, ext), in)
		if out := own.SanitizedFile(c); out != "" {
			write(dir, fmt.Sprintf("%02d-out.%s", i, ext), out)
		} else {
			fmt.Printf("%02d-in.%s\trejected\n", i, ext)
		}
	}
}

func write(dir, name, b64 string) {
	b, err := base64.StdEncoding.DecodeString(b64)
	if err != nil {
		fail(err)
	}
	if err := os.WriteFile(filepath.Join(dir, name), b, 0o644); err != nil {
		fail(err)
	}
}

func fail(err error) {
	fmt.Fprintln(os.Stderr, err)
	os.Exit(1)
}
