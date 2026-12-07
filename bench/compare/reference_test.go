package compare

import (
	"slices"
	"testing"
)

// excelize, a Go reference that runs in CI, reads the generated large workbook as this Gear does (launchpad
// docs/platform/gears.md section 2.4: a differential check stays a test). Both must give every case's expected
// values, which bench/cases/large.go computes from the cell formula, not from either reader.
func TestExcelizeReadsTheLargeWorkbookAsThisGear(t *testing.T) {
	parts, err := Find([]string{"xlsx 大文件流式读"})
	if err != nil {
		t.Fatal(err)
	}
	p := parts[0]
	cases, echo, err := p.Cases(root)
	if err != nil {
		t.Fatal(err)
	}
	for _, name := range []string{Own, "excelize"} {
		i := slices.IndexFunc(p.Candidates, func(c Candidate) bool { return c.Name == name })
		if i < 0 {
			t.Fatalf("no candidate %s", name)
		}
		c := p.Candidates[i]
		for _, k := range cases {
			if !p.Passes(c, c.Input(k), k, echo) {
				t.Errorf("%s: %v differs from the expected values", name, k["note"])
			}
		}
	}
}
