package office

import (
	"archive/zip"
	"bytes"
	"encoding/base64"
	"encoding/json"
	"io"
	"log/slog"
	"maps"
	"math"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"reflect"
	"slices"
	"strings"
	"sync"
	"testing"

	gearkit "github.com/ZhijieGears/gearkit/go"
	"github.com/ZhijieGears/gearkit/go/datapack"
	"go.yaml.in/yaml/v4"

	"github.com/ZhijieGears/office/ops"
)

func dataDir(t *testing.T) string {
	t.Helper()
	dir := t.TempDir()
	if err := datapack.Install(dir, Manifest); err != nil {
		t.Fatal(err)
	}
	return dir
}

func serverWith(t *testing.T, dir string, c gearkit.Config) *httptest.Server {
	t.Helper()
	h, err := Open(dir, c)
	if err != nil {
		t.Fatal(err)
	}
	s := httptest.NewServer(gearkit.Mux(gearkit.Gear{Name: "office", Version: "test", Manifest: Manifest, Handler: h},
		false, slog.New(slog.NewJSONHandler(io.Discard, nil))))
	t.Cleanup(s.Close)
	return s
}

func paths(t *testing.T) map[string]string {
	t.Helper()
	b, err := os.ReadFile(filepath.Join("contract", "openapi.yaml"))
	if err != nil {
		t.Fatal(err)
	}
	out := map[string]string{}
	path := ""
	for _, line := range strings.Split(string(b), "\n") {
		if strings.HasPrefix(line, "  /") && strings.HasSuffix(line, ":") {
			path = strings.TrimSuffix(strings.TrimSpace(line), ":")
		} else if id, ok := strings.CutPrefix(strings.TrimSpace(line), "operationId: "); ok {
			out[id] = path
		}
	}
	return out
}

var batch = map[string]struct {
	field string
	item  []string
}{
	"readDocx":        {"files", []string{"input"}},
	"readXlsx":        {"files", []string{"input"}},
	"readPptx":        {"files", []string{"input"}},
	"readVsdx":        {"files", []string{"input"}},
	"acceptRevisions": {"files", []string{"input"}},
	"sanitize":        {"files", []string{"input"}},
	"removeHidden":    {"files", []string{"input"}},
	"composeDocx":     {"", nil},
	"splitDocx":       {"", nil},
}

func described(t *testing.T, r map[string]any) {
	t.Helper()
	if f, ok := r["file"].(string); ok {
		r["file"] = describe(t, f)
	}
	if fs, ok := r["files"].([]any); ok {
		for i, f := range fs {
			s, ok := f.(string)
			if !ok {
				t.Fatalf("files[%d]: %v", i, f)
			}
			fs[i] = describe(t, s)
		}
	}
}

func describe(t *testing.T, file string) map[string]any {
	t.Helper()
	data, err := base64.StdEncoding.DecodeString(file)
	if err != nil {
		t.Fatal(err)
	}
	z, err := zip.NewReader(bytes.NewReader(data), int64(len(data)))
	if err != nil {
		t.Fatal(err)
	}
	parts := []any{}
	names := []string{}
	for _, e := range z.File {
		names = append(names, "/"+e.Name)
	}
	slices.Sort(names)
	for _, n := range names {
		parts = append(parts, n)
	}
	var read json.Marshaler
	l := ops.DefaultLimits()
	switch {
	case slices.ContainsFunc(names, func(n string) bool { return strings.HasPrefix(n, "/word/") }):
		r := ops.ReadDocx(data, l, false)
		read = &r
	case slices.ContainsFunc(names, func(n string) bool { return strings.HasPrefix(n, "/xl/") }):
		r := ops.ReadXlsx(data, l, ops.XlsxOptions{First: 1, Formulas: true})
		read = &r
	case slices.ContainsFunc(names, func(n string) bool { return strings.HasPrefix(n, "/ppt/") }):
		r := ops.ReadPptx(data, l, false)
		read = &r
	default:
		r := ops.ReadVsdx(data, l)
		read = &r
	}
	b, err := read.MarshalJSON()
	if err != nil {
		t.Fatal(err)
	}
	var got map[string]any
	if err := json.Unmarshal(b, &got); err != nil {
		t.Fatal(err)
	}
	return map[string]any{"parts": parts, "read": got}
}

func item(c map[string]any, keys []string) any {
	if len(keys) == 1 {
		return c[keys[0]]
	}
	m := map[string]any{}
	for _, k := range keys {
		from, to, ok := strings.Cut(k, ":")
		if !ok {
			to = from
		}
		m[to] = c[from]
	}
	return m
}

func results(c map[string]any, keys []string) map[string]any {
	r := map[string]any{}
	for k, v := range c {
		if k != "params" && k != "note" && !slices.ContainsFunc(keys, func(key string) bool { return strings.Split(key, ":")[0] == k }) {
			r[k] = v
		}
	}
	return r
}

func post(t *testing.T, url string, body any) (int, string, []byte) {
	t.Helper()
	b, _ := json.Marshal(body)
	resp, err := http.Post(url, "application/json", bytes.NewReader(b))
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = resp.Body.Close() }()
	out, _ := io.ReadAll(resp.Body)
	return resp.StatusCode, resp.Header.Get("Content-Type"), out
}

func TestManifestListsEveryOperation(t *testing.T) {
	if !strings.Contains(string(Manifest), "name: office\n") {
		t.Fatalf("manifest: %s", Manifest)
	}
	for op := range paths(t) {
		if !strings.Contains(string(Manifest), "  "+op+":") {
			t.Errorf("gear.yaml does not list %s", op)
		}
	}
}

func TestServes(t *testing.T) {
	dir := dataDir(t)
	if len(paths(t)) == 0 {
		if _, err := Open(dir, gearkit.Config{}); err == nil {
			t.Fatal("the Gear starts without any operation in its contract")
		}
		return
	}
	s := serverWith(t, dir, gearkit.Config{})
	resp, err := http.Get(s.URL + "/manifest")
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = resp.Body.Close() }()
	if b, _ := io.ReadAll(resp.Body); !bytes.Equal(b, Manifest) {
		t.Errorf("manifest: %s", b)
	}
	code, _, body := post(t, s.URL+"/nope", map[string]any{})
	if code != http.StatusNotFound || !strings.Contains(string(body), gearkit.CodeNotFound) {
		t.Errorf("unknown path: %d %s", code, body)
	}
}

func TestCasesOverHTTP(t *testing.T) {
	paths := paths(t)
	files, _ := filepath.Glob(filepath.Join("tests", "cases", "*.json"))
	if len(files) != len(paths) {
		t.Fatalf("%d case files for %d operations", len(files), len(paths))
	}
	if len(files) == 0 {
		return
	}
	dir := dataDir(t)
	for mode, c := range gearkit.LoadModes() {
		t.Run(mode, func(t *testing.T) { casesOverHTTP(t, serverWith(t, dir, c), paths, files) })
	}
}

func casesOverHTTP(t *testing.T, s *httptest.Server, paths map[string]string, files []string) {
	for _, path := range files {
		raw, _ := os.ReadFile(path)
		var f struct {
			Operation string           `json:"operation"`
			Cases     []map[string]any `json:"cases"`
		}
		if err := json.Unmarshal(raw, &f); err != nil {
			t.Fatal(err)
		}
		in, ok := batch[f.Operation]
		if !ok {
			t.Fatalf("%s: no batch field for %s", path, f.Operation)
		}
		if in.field == "" {
			for _, c := range f.Cases {
				code, _, body := post(t, s.URL+paths[f.Operation], c["request"])
				var got map[string]any
				if code != http.StatusOK || json.Unmarshal(body, &got) != nil {
					t.Fatalf("%s: status %d %s", f.Operation, code, body)
				}
				described(t, got)
				want := maps.Clone(c)
				delete(want, "request")
				delete(want, "note")
				if !reflect.DeepEqual(got, want) {
					t.Errorf("%s %v:\n got  %v\n want %v", f.Operation, c["note"], got, want)
				}
			}
			continue
		}
		batches := map[string][]map[string]any{}
		var order []string
		for _, c := range f.Cases {
			key, _ := json.Marshal(c["params"])
			if _, ok := batches[string(key)]; !ok {
				order = append(order, string(key))
			}
			batches[string(key)] = append(batches[string(key)], c)
		}
		limit := maxItems(t, paths[f.Operation], in.field)
		for _, key := range order {
			for cases := range slices.Chunk(batches[key], limit) {
				postBatch(t, s, paths[f.Operation], f.Operation, key, in.field, in.item, cases)
			}
		}
	}
}

// postBatch sends cases as one request of the batch field and compares each result.
func postBatch(t *testing.T, s *httptest.Server, path, op, key, field string, keys []string, cases []map[string]any) {
	t.Helper()
	req := map[string]any{}
	if p, ok := cases[0]["params"].(map[string]any); ok {
		maps.Copy(req, p)
	}
	items := []any{}
	for _, c := range cases {
		items = append(items, item(c, keys))
	}
	req[field] = items
	code, _, body := post(t, s.URL+path, req)
	if code != http.StatusOK {
		t.Fatalf("%s: status %d %s", op, code, body)
	}
	var got struct{ Results []map[string]any }
	if err := json.Unmarshal(body, &got); err != nil {
		t.Fatal(err)
	}
	if len(got.Results) != len(cases) {
		t.Fatalf("%s %s: %d results for %d cases", op, key, len(got.Results), len(cases))
	}
	for i, c := range cases {
		described(t, got.Results[i])
		if want := results(c, keys); !reflect.DeepEqual(got.Results[i], want) {
			t.Errorf("%s %v %v %v:\n got  %v\n want %v", op, c["note"], item(c, keys), c["params"], got.Results[i], want)
		}
	}
}

// maxItems reads the contract's maxItems of the batch field in the request body of path, following $ref; without
// one, a batch holds every case.
func maxItems(t *testing.T, path, field string) int {
	t.Helper()
	b, err := os.ReadFile(filepath.Join("contract", "openapi.yaml"))
	if err != nil {
		t.Fatal(err)
	}
	var doc map[string]any
	if err := yaml.Unmarshal(b, &doc); err != nil {
		t.Fatal(err)
	}
	at := func(v any, keys ...string) any {
		for _, k := range keys {
			m, _ := v.(map[string]any)
			v = m[k]
			if r, _ := v.(map[string]any); r != nil {
				if ref, ok := r["$ref"].(string); ok {
					v = doc
					for _, part := range strings.Split(strings.TrimPrefix(ref, "#/"), "/") {
						v = v.(map[string]any)[part]
					}
				}
			}
		}
		return v
	}
	n, ok := at(doc, "paths", path, "post", "requestBody", "content", "application/json", "schema", "properties", field, "maxItems").(int)
	if !ok {
		return math.MaxInt
	}
	return n
}

var rejected = []struct {
	name, path string
	body       any
}{
	{"no files", "/docx/read", map[string]any{}},
	{"empty batch", "/xlsx/read", map[string]any{"files": []string{}}},
	{"too many files", "/pptx/read", map[string]any{"files": make([]string, 11)}},
	{"row count zero", "/xlsx/read", map[string]any{"files": []string{"UEs="}, "rows": map[string]any{"count": 0}}},
	{"compose without parts", "/docx/compose", map[string]any{"base": "UEs=", "parts": []any{}}},
	{"compose part with marker and break", "/docx/compose", map[string]any{"base": "UEs=", "parts": []any{map[string]any{"file": "UEs=", "marker": "{{x}}", "break": "page"}}}},
	{"compose unknown break", "/docx/compose", map[string]any{"base": "UEs=", "parts": []any{map[string]any{"file": "UEs=", "break": "column"}}}},
	{"split without at", "/docx/split", map[string]any{"file": "UEs="}},
	{"split level 10", "/docx/split", map[string]any{"file": "UEs=", "at": "heading", "level": 10}},
	{"sanitize unknown kind", "/sanitize", map[string]any{"files": []string{"UEs="}, "remove": []string{"scripts"}}},
	{"sanitize nothing to remove", "/sanitize", map[string]any{"files": []string{"UEs="}, "remove": []string{}}},
	{"remove-hidden repeated kind", "/remove-hidden", map[string]any{"files": []string{"UEs="}, "remove": []string{"notes", "notes"}}},
}

func TestRejectedRequests(t *testing.T) {
	server := sync.OnceValue(func() *httptest.Server { return serverWith(t, dataDir(t), gearkit.Config{}) })
	for _, c := range rejected {
		code, ct, body := post(t, server().URL+c.path, c.body)
		var p map[string]any
		_ = json.Unmarshal(body, &p)
		if code != http.StatusBadRequest || ct != "application/problem+json" || p["code"] != gearkit.CodeInvalidRequest || p["retryable"] != false {
			t.Errorf("%s: %d %s %s", c.name, code, ct, body)
		}
	}
}

func TestConfiguredLimits(t *testing.T) {
	dir := dataDir(t)
	doc := func(t *testing.T) string {
		t.Helper()
		var b bytes.Buffer
		z := zip.NewWriter(&b)
		for _, p := range []struct{ name, body string }{
			{"[Content_Types].xml", `<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>`},
			{"_rels/.rels", `<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="r1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>`},
			{"word/document.xml", `<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>` + strings.Repeat("a", 4000) + `</w:t></w:r></w:p></w:body></w:document>`},
		} {
			w, err := z.Create(p.name)
			if err != nil {
				t.Fatal(err)
			}
			if _, err := io.WriteString(w, p.body); err != nil {
				t.Fatal(err)
			}
		}
		if err := z.Close(); err != nil {
			t.Fatal(err)
		}
		return base64.StdEncoding.EncodeToString(b.Bytes())
	}(t)
	for _, c := range []struct {
		name, config string
		want         any
	}{
		{"defaults", ``, nil},
		{"parts", `{"limits": {"parts": 2}}`, "too_many_parts"},
		{"file bytes", `{"limits": {"file_bytes": 100}}`, "too_large"},
		{"unpacked bytes", `{"limits": {"unpacked_bytes": 1000}}`, "too_large"},
		{"ratio within the 1 MiB grace", `{"limits": {"ratio": 1}}`, nil},
	} {
		s := serverWith(t, dir, gearkit.Config{Raw: []byte(c.config)})
		code, _, body := post(t, s.URL+"/docx/read", map[string]any{"files": []string{doc}})
		var got struct {
			Results []struct{ Problems []any }
		}
		if code != http.StatusOK || json.Unmarshal(body, &got) != nil || len(got.Results) != 1 {
			t.Fatalf("%s: %d %s", c.name, code, body)
		}
		var problem any
		if len(got.Results[0].Problems) > 0 {
			problem = got.Results[0].Problems[0]
		}
		if problem != c.want {
			t.Errorf("%s: problems %v, want %v", c.name, got.Results[0].Problems, c.want)
		}
	}
	for _, config := range []string{`{"limits": {"parts": 0}}`, `{"limits": {"ratio": 1101}}`, `{"limits": {"file_bytes": 104857601}}`} {
		if _, err := Open(dir, gearkit.Config{Raw: []byte(config)}); err == nil {
			t.Errorf("%s: the Gear starts", config)
		}
	}
}
