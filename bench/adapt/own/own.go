// Package own calls this Gear in process. A Prepare function turns a case into the generated request once,
// outside the timing (devkit v0.13.0 README, bench/); the Run functions only call the operation.
package own

import (
	"archive/zip"
	"bytes"
	"context"
	"encoding/base64"
	"encoding/json"
	"maps"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"sync"

	gearkit "github.com/ZhijieGears/gearkit/go"
	"github.com/ZhijieGears/gearkit/go/datapack"

	"github.com/ZhijieGears/office"
	"github.com/ZhijieGears/office/gen"
	"github.com/ZhijieGears/office/ops"
)

var gear = sync.OnceValue(func() *office.Gear {
	dir := filepath.Join(os.TempDir(), "office-bench-data")
	if err := os.MkdirAll(dir, 0o755); err != nil {
		panic(err)
	}
	if err := datapack.Install(dir, office.Manifest); err != nil {
		panic(err)
	}
	g, _, err := office.New(dir, gearkit.Config{})
	if err != nil {
		panic(err)
	}
	return g
})

type request interface{ UnmarshalJSON([]byte) error }

func prepare[R any, P interface {
	*R
	request
}](c map[string]any) any {
	body, ok := c["request"].(map[string]any)
	if !ok {
		body = map[string]any{}
		if p, ok := c["params"].(map[string]any); ok {
			maps.Copy(body, p)
		}
		body["files"] = []any{c["input"]}
	}
	b, err := json.Marshal(body)
	if err != nil {
		panic(err)
	}
	p := P(new(R))
	if err := p.UnmarshalJSON(b); err != nil {
		panic(err)
	}
	return p
}

var (
	PrepareReadDocx     = prepare[gen.ReadDocxRequest]
	PrepareReadXlsx     = prepare[gen.ReadXlsxRequest]
	PrepareReadPptx     = prepare[gen.ReadPptxRequest]
	PrepareFiles        = prepare[gen.FilesRequest]
	PrepareCompose      = prepare[gen.ComposeRequest]
	PrepareSplit        = prepare[gen.SplitRequest]
	PrepareSanitize     = prepare[gen.SanitizeRequest]
	PrepareRemoveHidden = prepare[gen.RemoveHiddenRequest]
)

func as[T any](v any) T {
	t, _ := v.(T)
	return t
}

func first[T any](rs []T) *T { return &rs[0] }

var ctx = context.Background()

func ReadDocx(in any) any {
	r, _ := gear().ReadDocx(ctx, as[*gen.ReadDocxRequest](in))
	return first(r.Results)
}

func ReadXlsx(in any) any {
	r, _ := gear().ReadXlsx(ctx, as[*gen.ReadXlsxRequest](in))
	return first(r.Results)
}

func ReadPptx(in any) any {
	r, _ := gear().ReadPptx(ctx, as[*gen.ReadPptxRequest](in))
	return first(r.Results)
}

func ReadVsdx(in any) any {
	r, _ := gear().ReadVsdx(ctx, as[*gen.FilesRequest](in))
	return first(r.Results)
}

func Accept(in any) any {
	r, _ := gear().AcceptRevisions(ctx, as[*gen.FilesRequest](in))
	return first(r.Results)
}

func Compose(in any) any {
	r, _ := gear().ComposeDocx(ctx, as[*gen.ComposeRequest](in))
	return r
}

func Split(in any) any {
	r, _ := gear().SplitDocx(ctx, as[*gen.SplitRequest](in))
	return r
}

func Sanitize(in any) any {
	r, _ := gear().Sanitize(ctx, as[*gen.SanitizeRequest](in))
	return first(r.Results)
}

func RemoveHidden(in any) any {
	r, _ := gear().RemoveHidden(ctx, as[*gen.RemoveHiddenRequest](in))
	return first(r.Results)
}

func Described(result any) map[string]any {
	r, ok := result.(json.Marshaler)
	if !ok {
		panic("result is not a contract type")
	}
	b, err := r.MarshalJSON()
	if err != nil {
		panic(err)
	}
	var out map[string]any
	if err := json.Unmarshal(b, &out); err != nil {
		panic(err)
	}
	if f, ok := out["file"].(string); ok {
		out["file"] = describe(f)
	}
	if fs, ok := out["files"].([]any); ok {
		for i, f := range fs {
			s, _ := f.(string)
			fs[i] = describe(s)
		}
	}
	return out
}

func describe(file string) map[string]any {
	data, err := base64.StdEncoding.DecodeString(file)
	if err != nil {
		panic(err)
	}
	z, err := zip.NewReader(bytes.NewReader(data), int64(len(data)))
	if err != nil {
		panic(err)
	}
	var names []string
	for _, e := range z.File {
		names = append(names, "/"+e.Name)
	}
	slices.Sort(names)
	parts := make([]any, len(names))
	for i, n := range names {
		parts[i] = n
	}
	has := func(prefix string) bool {
		return slices.ContainsFunc(names, func(n string) bool { return strings.HasPrefix(n, prefix) })
	}
	l := ops.DefaultLimits()
	var read json.Marshaler
	switch {
	case has("/word/"):
		r := ops.ReadDocx(data, l, false)
		read = &r
	case has("/xl/"):
		r := ops.ReadXlsx(data, l, ops.XlsxOptions{First: 1, Formulas: true})
		read = &r
	case has("/ppt/"):
		r := ops.ReadPptx(data, l, false)
		read = &r
	default:
		r := ops.ReadVsdx(data, l)
		read = &r
	}
	b, err := read.MarshalJSON()
	if err != nil {
		panic(err)
	}
	var got map[string]any
	if err := json.Unmarshal(b, &got); err != nil {
		panic(err)
	}
	return map[string]any{"parts": parts, "read": got}
}

// SanitizedFile is the cleaned file of a sanitize case, in base64, for the check with oletools 0.60.2 (bench/oletools).
func SanitizedFile(c map[string]any) string {
	return as[*gen.CleanResult](Sanitize(PrepareSanitize(c))).File.Value
}
