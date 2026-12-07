package office

import (
	"crypto/sha256"
	"encoding/base64"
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

	gearkit "github.com/ZhijieGears/gearkit/go"

	"github.com/ZhijieGears/office/internal/casejson"
)

// referenceFile holds another implementation's outputs for the cases of one case file (launchpad
// docs/platform/gears.md section 2.4, differential checks kept as tests). NotExpressed are the fields the reference
// cannot give at all; an entry's Differs are the fields where it gives another answer, and Skip says why an
// entry is not compared. Each reason is written next to the field.
type referenceFile struct {
	Reference    referenceHeader   `json:"reference"`
	Cases        string            `json:"cases"`
	NotExpressed map[string]string `json:"not_expressed"`
	Entries      []referenceEntry  `json:"entries"`
}

// referenceHeader names the reference exactly as candidates.yaml does, with the version and runtime the outputs came
// from and how it was called (launchpad docs/platform/gears.md section 2.4).
type referenceHeader struct {
	Name     string `json:"name"`
	Version  string `json:"version"`
	Runtime  string `json:"runtime"`
	Settings string `json:"settings"`
}

func (h referenceHeader) complete() bool {
	return h.Name != "" && h.Version != "" && h.Runtime != ""
}

type referenceEntry struct {
	Note    string            `json:"note"`
	Result  map[string]any    `json:"result"`
	Differs map[string]string `json:"differs"`
	Skip    string            `json:"skip"`
}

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
	if !r.Reference.complete() {
		out = append(out, "the reference header lacks name, version or runtime")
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

// oletoolsFile holds what oletools found in each sanitize case's input and in this Gear's output for it, with the
// output's SHA-256: oletools inspects files, so its verdict holds for those bytes only (launchpad
// docs/platform/gears.md section 2.4).
type oletoolsFile struct {
	Reference referenceHeader `json:"reference"`
	Cases     string          `json:"cases"`
	Entries   []oletoolsEntry `json:"entries"`
}

type oletoolsEntry struct {
	Note         string   `json:"note"`
	Input        []string `json:"input"`
	OutputSHA256 string   `json:"output_sha256"`
	Output       []string `json:"output"`
	Flagged      bool     `json:"flagged"`
	Kept         string   `json:"kept"`
	Skip         string   `json:"skip"`
}

func TestOletoolsFindsNothingLeftInTheSanitizedFiles(t *testing.T) {
	raw, err := os.ReadFile(filepath.Join("tests", "sources", "oletools", "sanitize.json"))
	if err != nil {
		t.Fatal(err)
	}
	var o oletoolsFile
	if err := json.Unmarshal(raw, &o); err != nil {
		t.Fatal(err)
	}
	f := readCases(t, filepath.Join("tests", "cases", o.Cases))
	if !o.Reference.complete() || len(o.Entries) != len(f.Cases) {
		t.Fatalf("reference %+v, %d entries for %d cases", o.Reference, len(o.Entries), len(f.Cases))
	}
	s := serverWith(t, dataDir(t), gearkit.Config{})
	path := paths(t)[f.Operation]
	in := batch[f.Operation]
	for i, c := range f.Cases {
		e := o.Entries[i]
		switch {
		case e.Note != c["note"]:
			t.Errorf("entry %d is %q, the case %q", i, e.Note, c["note"])
			continue
		case e.Skip != "":
			if valid, _ := c["valid"].(bool); valid {
				t.Errorf("%q: skipped, but this Gear writes an output for it", e.Note)
			}
			continue
		case e.Flagged != (e.Kept != ""):
			t.Errorf("%q: flagged %v, reason it is kept %q", e.Note, e.Flagged, e.Kept)
		}
		req := map[string]any{}
		if p, ok := c["params"].(map[string]any); ok {
			maps.Copy(req, p)
		}
		req[in.field] = []any{item(c, in.item)}
		code, _, body, err := post(s.URL+path, req)
		var got struct {
			Results []struct{ File string }
		}
		if err != nil || code != 200 || json.Unmarshal(body, &got) != nil || len(got.Results) != 1 {
			t.Errorf("%q: status %d %s %v", e.Note, code, body, err)
			continue
		}
		out, err := base64.StdEncoding.DecodeString(got.Results[0].File)
		if err != nil {
			t.Errorf("%q: %v", e.Note, err)
			continue
		}
		if sum := fmt.Sprintf("%x", sha256.Sum256(out)); sum != e.OutputSHA256 {
			t.Errorf("%q: the output is now %s, not the %s oletools inspected: run oletools on it again (README)", e.Note, sum, e.OutputSHA256)
		}
	}
}
