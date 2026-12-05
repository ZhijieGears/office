package cases

import (
	"encoding/json"
	"os"
	"path/filepath"
)

type Case struct {
	File string
	Case map[string]any
}

func Read(files ...string) func() []Case {
	return func() []Case {
		var out []Case
		for _, name := range files {
			b, err := os.ReadFile(filepath.Join("..", "tests", "cases", name))
			if err != nil {
				panic(err)
			}
			var f struct {
				Cases []map[string]any `json:"cases"`
			}
			if err := json.Unmarshal(b, &f); err != nil {
				panic(err)
			}
			for _, c := range f.Cases {
				out = append(out, Case{name, c})
			}
		}
		return out
	}
}
