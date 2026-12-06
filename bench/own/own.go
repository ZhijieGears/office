package own

import (
	"archive/zip"
	"bytes"
	"context"
	"encoding/base64"
	"encoding/json"
	"os"
	"path/filepath"
	"reflect"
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

var requests sync.Map

func requestOf[R any, P interface {
	*R
	request
}](c map[string]any) P {
	id := caseKey{reflect.TypeFor[R](), reflect.ValueOf(c).Pointer()}
	if v, ok := requests.Load(id); ok {
		if cached, ok := v.(cachedRequest[P]); ok {
			return cached.request
		}
	}
	body := map[string]any{}
	if r, ok := c["request"]; ok {
		body, _ = r.(map[string]any)
	} else {
		if p, ok := c["params"].(map[string]any); ok {
			for k, v := range p {
				body[k] = v
			}
		}
		body["files"] = []any{c["input"]}
	}
	b, err := json.Marshal(body)
	if err != nil {
		panic(err)
	}
	var r R
	p := P(&r)
	if err := p.UnmarshalJSON(b); err != nil {
		panic(err)
	}
	requests.Store(id, cachedRequest[P]{c, p})
	return p
}

type cachedRequest[P any] struct {
	alive   map[string]any
	request P
}

type caseKey struct {
	t reflect.Type
	m uintptr
}

func first[T any](rs []T) *T { return &rs[0] }

var ctx = context.Background()

func ReadDocx(c map[string]any) any {
	r, _ := gear().ReadDocx(ctx, requestOf[gen.ReadDocxRequest](c))
	return first(r.Results)
}

func ReadXlsx(c map[string]any) any {
	r, _ := gear().ReadXlsx(ctx, requestOf[gen.ReadXlsxRequest](c))
	return first(r.Results)
}

func ReadPptx(c map[string]any) any {
	r, _ := gear().ReadPptx(ctx, requestOf[gen.ReadPptxRequest](c))
	return first(r.Results)
}

func ReadVsdx(c map[string]any) any {
	r, _ := gear().ReadVsdx(ctx, requestOf[gen.FilesRequest](c))
	return first(r.Results)
}

func Accept(c map[string]any) any {
	r, _ := gear().AcceptRevisions(ctx, requestOf[gen.FilesRequest](c))
	return first(r.Results)
}

func Compose(c map[string]any) any {
	r, _ := gear().ComposeDocx(ctx, requestOf[gen.ComposeRequest](c))
	return r
}

func Split(c map[string]any) any {
	r, _ := gear().SplitDocx(ctx, requestOf[gen.SplitRequest](c))
	return r
}

func Sanitize(c map[string]any) any {
	r, _ := gear().Sanitize(ctx, requestOf[gen.SanitizeRequest](c))
	return first(r.Results)
}

func RemoveHidden(c map[string]any) any {
	r, _ := gear().RemoveHidden(ctx, requestOf[gen.RemoveHiddenRequest](c))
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
	r, _ := gear().Sanitize(ctx, requestOf[gen.SanitizeRequest](c))
	return first(r.Results).File.Value
}
