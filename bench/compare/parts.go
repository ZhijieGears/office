package compare

import (
	"fmt"
	"slices"

	"github.com/ZhijieGears/devkit/go/bench"

	"github.com/ZhijieGears/office/bench/adapt/excelize"
	"github.com/ZhijieGears/office/bench/adapt/own"
	"github.com/ZhijieGears/office/bench/adapt/stetdoc"
	"github.com/ZhijieGears/office/bench/adapt/vsdxgo"
	"github.com/ZhijieGears/office/bench/cases"
	"github.com/ZhijieGears/office/internal/casejson"
)

const Own = "自己写"

type Candidate struct {
	Name      string
	Footprint string
	Prepare   func(c map[string]any) any
	Run       func(in any) any
	Same      bool
}

func (c Candidate) Input(k map[string]any) any {
	if c.Prepare == nil {
		return k
	}
	return c.Prepare(k)
}

type Part struct {
	Name       string
	Input      []string
	Candidates []Candidate
	Check      func(got any, k map[string]any) bool
}

var (
	batchInput   = []string{"input"}
	requestInput = []string{"request"}
)

var Parts = []Part{
	{Name: "docx 读取", Input: batchInput, Candidates: []Candidate{{Name: Own, Footprint: "own-docx", Prepare: own.PrepareReadDocx, Run: own.ReadDocx}}},
	{Name: "xlsx 读取", Input: batchInput, Candidates: []Candidate{
		{Name: Own, Footprint: "own-xlsx", Prepare: own.PrepareReadXlsx, Run: own.ReadXlsx},
		{Name: "excelize", Footprint: "excelize", Prepare: excelize.Prepare, Run: excelize.ReadXlsx, Same: true},
	}},
	{Name: "xlsx 大文件流式读", Input: batchInput, Candidates: []Candidate{
		{Name: Own, Footprint: "own-xlsx-large", Prepare: own.PrepareReadXlsx, Run: own.ReadXlsx},
		{Name: "excelize", Footprint: "excelize-large", Prepare: excelize.Prepare, Run: excelize.ReadXlsx, Same: true},
	}},
	{Name: "pptx 读取", Input: batchInput, Candidates: []Candidate{{Name: Own, Footprint: "own-pptx", Prepare: own.PrepareReadPptx, Run: own.ReadPptx}}},
	{Name: "接受修订", Input: batchInput, Check: readBack(batchInput), Candidates: []Candidate{
		{Name: Own, Footprint: "own-accept", Prepare: own.PrepareFiles, Run: own.Accept},
		{Name: "stetdoc@wasm", Footprint: "stetdoc", Prepare: stetdoc.Prepare, Run: stetdoc.Accept, Same: true},
	}},
	{Name: "docx 合并与插入片段", Input: requestInput, Check: readBack(requestInput), Candidates: []Candidate{{Name: Own, Footprint: "own-compose", Prepare: own.PrepareCompose, Run: own.Compose}}},
	{Name: "docx 拆分", Input: requestInput, Check: readBack(requestInput), Candidates: []Candidate{{Name: Own, Footprint: "own-split", Prepare: own.PrepareSplit, Run: own.Split}}},
	{Name: "vsdx 读取", Input: batchInput, Candidates: []Candidate{
		{Name: Own, Footprint: "own-vsdx", Prepare: own.PrepareFiles, Run: own.ReadVsdx},
		{Name: "wijnberg-net/vsdx-go", Footprint: "vsdxgo", Prepare: vsdxgo.Prepare, Run: vsdxgo.ReadVsdx, Same: true},
	}},
	{Name: "消毒", Input: batchInput, Check: readBack(batchInput), Candidates: []Candidate{{Name: Own, Footprint: "own-sanitize", Prepare: own.PrepareSanitize, Run: own.Sanitize}}},
	{Name: "清除隐藏信息", Input: batchInput, Check: readBack(batchInput), Candidates: []Candidate{{Name: Own, Footprint: "own-hidden", Prepare: own.PrepareRemoveHidden, Run: own.RemoveHidden}}},
}

func readBack(input []string) func(got any, k map[string]any) bool {
	return func(got any, k map[string]any) bool {
		return casejson.Matches(own.Described(got), k, input, nil)
	}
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

func (p Part) Cases(root string) ([]map[string]any, []string, error) {
	src, err := cases.Of(p.Name)
	if err != nil {
		return nil, nil, err
	}
	return src.Read(p.Name, root)
}

func (p Part) BenchCandidates(cs []map[string]any, echo []string) []bench.Candidate {
	out := make([]bench.Candidate, len(p.Candidates))
	for i, c := range p.Candidates {
		out[i] = bench.Candidate{Calls: make([]func(), len(cs)), Pass: make([]bool, len(cs)), Same: c.Same}
		for j, k := range cs {
			in := c.Input(k)
			out[i].Calls[j] = func() { c.Run(in) }
			out[i].Pass[j] = p.Passes(c, in, k, echo)
		}
	}
	return out
}

func (p Part) Passes(c Candidate, in any, k map[string]any, echo []string) (pass bool) {
	defer func() {
		if recover() != nil {
			pass = false
		}
	}()
	if p.Check != nil {
		return p.Check(c.Run(in), k)
	}
	return casejson.Matches(c.Run(in), k, p.Input, echo)
}
