package compare

import (
	"encoding/json"
	"fmt"
	"os"
	"path/filepath"
	"reflect"
	"slices"
	"strings"
)

const Own = "自己写"

type Candidate struct {
	Name      string
	Footprint string
	Run       func(c map[string]any) any
	Same      bool
}

type Part struct {
	Name       string
	File       string
	Select     func(c map[string]any) bool
	Input      []string
	Candidates []Candidate
}

var Parts []Part

func Find(names []string) ([]Part, error) {
	if len(names) == 0 {
		return Parts, nil
	}
	var out []Part
	for _, n := range names {
		i := slices.IndexFunc(Parts, func(p Part) bool { return p.Name == n })
		if i < 0 {
			return nil, fmt.Errorf("no part named %q", n)
		}
		out = append(out, Parts[i])
	}
	return out, nil
}

func (p Part) OwnIndex() int {
	return slices.IndexFunc(p.Candidates, func(c Candidate) bool { return c.Name == Own })
}

func (p Part) Cases(root string) ([]map[string]any, error) {
	b, err := os.ReadFile(filepath.Join(root, "tests", "cases", p.File))
	if err != nil {
		return nil, err
	}
	var f struct {
		Cases []map[string]any `json:"cases"`
	}
	if err := json.Unmarshal(b, &f); err != nil {
		return nil, fmt.Errorf("%s: %w", p.File, err)
	}
	var out []map[string]any
	for _, c := range f.Cases {
		if p.Select == nil || p.Select(c) {
			out = append(out, c)
		}
	}
	if len(out) == 0 {
		return nil, fmt.Errorf("%s: no cases in %s", p.Name, p.File)
	}
	return out, nil
}

func (p Part) Passes(c Candidate, k map[string]any) (pass bool) {
	defer func() {
		if recover() != nil {
			pass = false
		}
	}()
	b, err := json.Marshal(c.Run(k))
	if err != nil {
		return false
	}
	var got any
	if err := json.Unmarshal(b, &got); err != nil {
		return false
	}
	want := map[string]any{}
	for f, v := range k {
		if f != "params" && !slices.ContainsFunc(p.Input, func(in string) bool { return strings.Split(in, ":")[0] == f }) {
			want[f] = v
		}
	}
	return reflect.DeepEqual(got, want)
}
