package compare

import (
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/ZhijieGears/devkit/go/bench"
)

var root = filepath.Join("..", "..")

func TestCorrectness(t *testing.T) {
	for _, p := range Parts {
		cases, err := p.Cases(root)
		if err != nil {
			t.Fatal(err)
		}
		for _, c := range p.Candidates {
			passed := 0
			for _, k := range cases {
				if p.Passes(c, k) {
					passed++
				}
			}
			t.Logf("CASES\t%s\t%s\t%d/%d", p.Name, c.Name, passed, len(cases))
		}
	}
}

func BenchmarkParts(b *testing.B) {
	var names []string
	for _, n := range strings.Split(os.Getenv("PARTS"), "\n") {
		if n != "" {
			names = append(names, n)
		}
	}
	parts, err := Find(names)
	if err != nil {
		b.Fatal(err)
	}
	for _, p := range parts {
		cases, err := p.Cases(root)
		if err != nil {
			b.Fatal(err)
		}
		cands := make([]bench.Candidate, len(p.Candidates))
		for i, c := range p.Candidates {
			cands[i] = bench.Candidate{Calls: make([]func(), len(cases)), Pass: make([]bool, len(cases)), Same: c.Same}
			for j, k := range cases {
				cands[i].Calls[j] = func() { c.Run(k) }
				cands[i].Pass[j] = p.Passes(c, k)
			}
		}
		b.Run(p.Name, func(b *testing.B) { bench.Part(b, p.OwnIndex(), cands) })
	}
}
