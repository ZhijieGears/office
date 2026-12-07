package office

import (
	"encoding/json"
	"fmt"
	"maps"
	"os"
	"path/filepath"
	"regexp"
	"slices"
	"strconv"
	"strings"
	"testing"

	"github.com/ZhijieGears/office/internal/casejson"
)

// referenceFile holds another implementation's outputs for the cases of one case file (launchpad
// docs/platform/gears.md section 2.4, differential checks kept as tests). NotExpressed are the fields the reference
// cannot give at all; an entry's Differs are the fields where it gives another answer, and Skip says why an
// entry is not compared. Each reason is written next to the field.
type referenceFile struct {
	Reference    string            `json:"reference"`
	Cases        string            `json:"cases"`
	NotExpressed map[string]string `json:"not_expressed"`
	Entries      []referenceEntry  `json:"entries"`
}

type referenceEntry struct {
	Note    string            `json:"note"`
	Result  map[string]any    `json:"result"`
	Differs map[string]string `json:"differs"`
	Skip    string            `json:"skip"`
}

// The reference's result for every case, compared with the case's expected values, which the case tests hold this
// Gear's answers to: entry by entry, leaving out only the fields named with a reason.
func TestReferenceOutputs(t *testing.T) {
	files, _ := filepath.Glob(filepath.Join("tests", "sources", "*.json"))
	if len(files) == 0 {
		t.Fatal("no reference outputs in tests/sources")
	}
	for _, path := range files {
		raw, err := os.ReadFile(path)
		if err != nil {
			t.Fatal(err)
		}
		var r referenceFile
		if err := casejson.Decode(raw, &r); err != nil {
			t.Fatalf("%s: %v", path, err)
		}
		for _, p := range referenceProblems(t, r) {
			t.Errorf("%s: %s", filepath.Base(path), p)
		}
	}
}

func referenceProblems(t *testing.T, r referenceFile) []string {
	f := readCases(t, filepath.Join("tests", "cases", r.Cases))
	byNote := map[string]map[string]any{}
	for _, c := range f.Cases {
		byNote[fmt.Sprint(c["note"])] = c
	}
	var out []string
	if r.Reference == "" {
		out = append(out, "no reference name and version")
	}
	seen := map[string]bool{}
	for _, e := range r.Entries {
		c, ok := byNote[e.Note]
		switch {
		case !ok:
			out = append(out, fmt.Sprintf("%q is not a case of %s", e.Note, r.Cases))
			continue
		case seen[e.Note]:
			out = append(out, fmt.Sprintf("%q twice", e.Note))
			continue
		}
		seen[e.Note] = true
		if e.Skip != "" {
			if len(e.Differs) > 0 {
				out = append(out, fmt.Sprintf("%q: skipped and with differences", e.Note))
			}
			continue
		}
		if e.Result == nil {
			out = append(out, fmt.Sprintf("%q: no result and no reason to skip", e.Note))
			continue
		}
		if err := described(e.Result); err != nil {
			out = append(out, fmt.Sprintf("%q: %v", e.Note, err))
			continue
		}
		got, want, err := normalized(e.Result, casejson.Expected(c, batch[f.Operation].item, f.Echo))
		if err != nil {
			out = append(out, fmt.Sprintf("%q: %v", e.Note, err))
			continue
		}
		left := slices.Concat(f.Echo, slices.Collect(maps.Keys(r.NotExpressed)))
		for p, why := range r.NotExpressed {
			if why == "" {
				out = append(out, fmt.Sprintf("not_expressed %s without a reason", p))
			}
		}
		differs := slices.Sorted(maps.Keys(e.Differs))
		if !casejson.Same(dropAll(got, slices.Concat(left, differs)), dropAll(want, slices.Concat(left, differs))) {
			out = append(out, fmt.Sprintf("%q: the reference gives\n %v\nwhere the case expects\n %v", e.Note, got, want))
			continue
		}
		for _, p := range differs {
			others := slices.Concat(left, slices.DeleteFunc(slices.Clone(differs), func(d string) bool { return d == p }))
			switch {
			case e.Differs[p] == "":
				out = append(out, fmt.Sprintf("%q: %s differs without a reason", e.Note, p))
			case casejson.Same(dropAll(got, others), dropAll(want, others)):
				out = append(out, fmt.Sprintf("%q: %s is listed as differing but agrees", e.Note, p))
			}
		}
	}
	for _, c := range f.Cases {
		if !seen[fmt.Sprint(c["note"])] {
			out = append(out, fmt.Sprintf("case %q has no entry", c["note"]))
		}
	}
	return out
}

func normalized(a, b any) (any, any, error) {
	var out [2]any
	for i, v := range []any{a, b} {
		raw, err := json.Marshal(v)
		if err != nil {
			return nil, nil, err
		}
		if err := casejson.Decode(raw, &out[i]); err != nil {
			return nil, nil, err
		}
	}
	return out[0], out[1], nil
}

var pathStep = regexp.MustCompile(`^([^.\[]+)((?:\[\d+\])*)`)

// dropAll leaves out the given paths. A path is field names joined by dots, each optionally followed by list
// indexes ("sheets[0].rows[2].hidden"); a field name met on a list applies to every element, and an indexed element
// is replaced by null so that the elements after it keep their places.
func dropAll(v any, paths []string) any {
	for _, p := range paths {
		v = drop(v, p)
	}
	return v
}

func drop(v any, path string) any {
	m := pathStep.FindStringSubmatch(path)
	if m == nil {
		return v
	}
	rest := strings.TrimPrefix(path[len(m[0]):], ".")
	var idx []int
	for _, s := range strings.Split(strings.Trim(m[2], "[]"), "][") {
		if n, err := strconv.Atoi(s); err == nil {
			idx = append(idx, n)
		}
	}
	switch x := v.(type) {
	case []any:
		out := make([]any, len(x))
		for i, e := range x {
			out[i] = drop(e, path)
		}
		return out
	case map[string]any:
		inner, ok := x[m[1]]
		if !ok {
			return v
		}
		out := maps.Clone(x)
		if len(idx) == 0 && rest == "" {
			delete(out, m[1])
			return out
		}
		out[m[1]] = dropIn(inner, idx, rest)
		return out
	}
	return v
}

func dropIn(v any, idx []int, rest string) any {
	if len(idx) == 0 {
		return drop(v, rest)
	}
	l, ok := v.([]any)
	if !ok || idx[0] >= len(l) {
		return v
	}
	out := slices.Clone(l)
	if len(idx) == 1 && rest == "" {
		out[idx[0]] = nil
	} else {
		out[idx[0]] = dropIn(l[idx[0]], idx[1:], rest)
	}
	return out
}

func TestDropLeavesOutPaths(t *testing.T) {
	var v any
	if err := casejson.Decode([]byte(`{"a": 1, "b": [{"c": 1, "d": 2}, {"c": 3, "d": 4}], "e": [[5, 6]], "f": {"g": [7, 8]}}`), &v); err != nil {
		t.Fatal(err)
	}
	for _, k := range []struct {
		paths []string
		want  string
	}{
		{[]string{"a"}, `{"b": [{"c": 1, "d": 2}, {"c": 3, "d": 4}], "e": [[5, 6]], "f": {"g": [7, 8]}}`},
		{[]string{"b.c"}, `{"a": 1, "b": [{"d": 2}, {"d": 4}], "e": [[5, 6]], "f": {"g": [7, 8]}}`},
		{[]string{"b[1].d"}, `{"a": 1, "b": [{"c": 1, "d": 2}, {"c": 3}], "e": [[5, 6]], "f": {"g": [7, 8]}}`},
		{[]string{"b[0]"}, `{"a": 1, "b": [null, {"c": 3, "d": 4}], "e": [[5, 6]], "f": {"g": [7, 8]}}`},
		{[]string{"e[0][1]", "f.g[0]"}, `{"a": 1, "b": [{"c": 1, "d": 2}, {"c": 3, "d": 4}], "e": [[5, null]], "f": {"g": [null, 8]}}`},
		{[]string{"x", "b[5].c", "a.z"}, `{"a": 1, "b": [{"c": 1, "d": 2}, {"c": 3, "d": 4}], "e": [[5, 6]], "f": {"g": [7, 8]}}`},
	} {
		var want any
		if err := casejson.Decode([]byte(k.want), &want); err != nil {
			t.Fatal(err)
		}
		if got := dropAll(v, k.paths); !casejson.Same(got, want) {
			t.Errorf("dropAll %v = %v, want %v", k.paths, got, want)
		}
	}
}
