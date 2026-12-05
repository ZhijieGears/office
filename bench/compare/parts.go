package compare

import (
	"encoding/json"
	"fmt"
	"os"
	"path/filepath"
	"reflect"
	"slices"
	"strings"

	"github.com/ZhijieGears/office/bench/excelize"
	"github.com/ZhijieGears/office/bench/own"
	"github.com/ZhijieGears/office/bench/vsdxgo"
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
	Generate   func() []map[string]any
	Select     func(c map[string]any) bool
	Input      []string
	Candidates []Candidate
}

var (
	batchInput   = []string{"input"}
	requestInput = []string{"request"}
)

var Parts = []Part{
	{Name: "docx 读取", File: "read-docx.json", Input: batchInput, Candidates: []Candidate{{Name: Own, Footprint: "own", Run: own.ReadDocx}}},
	{Name: "xlsx 读取", File: "read-xlsx.json", Input: batchInput, Candidates: []Candidate{
		{Name: Own, Footprint: "own", Run: own.ReadXlsx},
		{Name: "excelize", Footprint: "excelize", Run: excelize.ReadXlsx, Same: true},
	}},
	{Name: "xlsx 大文件流式读", Generate: largeXlsx, Input: batchInput, Candidates: []Candidate{
		{Name: Own, Footprint: "own", Run: own.ReadXlsx},
		{Name: "excelize", Footprint: "excelize", Run: excelize.ReadXlsx, Same: true},
	}},
	{Name: "pptx 读取", File: "read-pptx.json", Input: batchInput, Candidates: []Candidate{{Name: Own, Footprint: "own", Run: own.ReadPptx}}},
	{Name: "接受修订", File: "accept-revisions.json", Input: batchInput, Candidates: []Candidate{{Name: Own, Footprint: "own", Run: own.Accept}}},
	{Name: "docx 合并与插入片段", File: "compose-docx.json", Input: requestInput, Candidates: []Candidate{{Name: Own, Footprint: "own", Run: own.Compose}}},
	{Name: "docx 拆分", File: "split-docx.json", Input: requestInput, Candidates: []Candidate{{Name: Own, Footprint: "own", Run: own.Split}}},
	{Name: "vsdx 读取", File: "read-vsdx.json", Input: batchInput, Candidates: []Candidate{
		{Name: Own, Footprint: "own", Run: own.ReadVsdx},
		{Name: "wijnberg-net/vsdx-go", Footprint: "vsdxgo", Run: vsdxgo.ReadVsdx, Same: true},
	}},
	{Name: "消毒", File: "sanitize.json", Input: batchInput, Candidates: []Candidate{{Name: Own, Footprint: "own", Run: own.Sanitize}}},
	{Name: "清除隐藏信息", File: "remove-hidden.json", Input: batchInput, Candidates: []Candidate{{Name: Own, Footprint: "own", Run: own.RemoveHidden}}},
}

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
	if p.Generate != nil {
		return p.Generate(), nil
	}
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
		if f != "params" && f != "note" && !slices.ContainsFunc(p.Input, func(in string) bool { return strings.Split(in, ":")[0] == f }) {
			want[f] = v
		}
	}
	return reflect.DeepEqual(got, want)
}
