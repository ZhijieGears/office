package cases

import (
	"fmt"
	"os"
	"path/filepath"

	"github.com/ZhijieGears/office/internal/casejson"
)

type Source struct {
	File     string
	Select   func(c map[string]any) bool
	Generate func() []map[string]any
}

var Sources = map[string]Source{
	"docx 读取":      {File: "read-docx.json"},
	"xlsx 读取":      {File: "read-xlsx.json"},
	"xlsx 大文件流式读":  {Generate: largeXlsx},
	"pptx 读取":      {File: "read-pptx.json"},
	"接受修订":         {File: "accept-revisions.json"},
	"docx 合并与插入片段": {File: "compose-docx.json"},
	"docx 拆分":      {File: "split-docx.json"},
	"vsdx 读取":      {File: "read-vsdx.json"},
	"消毒":           {File: "sanitize.json"},
	"清除隐藏信息":       {File: "remove-hidden.json"},
}

func Of(part string) (Source, error) {
	s, ok := Sources[part]
	if !ok {
		return Source{}, fmt.Errorf("no case source for part %q in bench/cases", part)
	}
	return s, nil
}

func (s Source) Read(part, root string) ([]map[string]any, []string, error) {
	var out []map[string]any
	var echo []string
	if s.File != "" {
		b, err := os.ReadFile(filepath.Join(root, "tests", "cases", s.File))
		if err != nil {
			return nil, nil, err
		}
		var f struct {
			Echo  []string         `json:"echo"`
			Cases []map[string]any `json:"cases"`
		}
		if err := casejson.Decode(b, &f); err != nil {
			return nil, nil, fmt.Errorf("%s: %w", s.File, err)
		}
		echo = f.Echo
		for _, c := range f.Cases {
			if s.Select == nil || s.Select(c) {
				out = append(out, c)
			}
		}
	}
	if s.Generate != nil {
		out = append(out, s.Generate()...)
	}
	if len(out) == 0 {
		return nil, nil, fmt.Errorf("%s: no cases selected from the file %q and none generated", part, s.File)
	}
	return out, echo, nil
}
