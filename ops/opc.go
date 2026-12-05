package ops

import (
	"archive/zip"
	"bytes"
	"errors"
	"fmt"
	"io"
	"path"
	"slices"
	"strings"
	"time"

	"github.com/ZhijieGears/office/gen"
)

type Limits struct {
	FileBytes     int64  `json:"file_bytes"`
	UnpackedBytes uint64 `json:"unpacked_bytes"`
	Parts         int    `json:"parts"`
	Ratio         uint64 `json:"ratio"`
}

func DefaultLimits() Limits {
	return Limits{FileBytes: 50 << 20, UnpackedBytes: 256 << 20, Parts: 10000, Ratio: 200}
}

const ratioGrace = 1 << 20

type FileError struct {
	Problem gen.FileProblem
	Detail  string
}

func (e *FileError) Error() string { return string(e.Problem) + ": " + e.Detail }

func fileErr(p gen.FileProblem, format string, args ...any) error {
	return &FileError{Problem: p, Detail: fmt.Sprintf(format, args...)}
}

func ProblemOf(err error) gen.FileProblem {
	if fe := (*FileError)(nil); errors.As(err, &fe) {
		return fe.Problem
	}
	return ProblemMalformed
}

type Kind int

const (
	KindOther Kind = iota
	KindWord
	KindExcel
	KindPowerPoint
	KindVisio
)

type Package struct {
	limits   Limits
	entries  []*zip.File
	byName   map[string]*zip.File
	types    contentTypes
	inflated uint64

	edits   map[string][]byte
	removed map[string]bool
	added   []string

	comment   string
	normalize bool
	rels      map[string][]Rel
}

var cfbMagic = []byte{0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1}

func OpenPackage(data []byte, l Limits) (*Package, error) {
	if int64(len(data)) > l.FileBytes {
		return nil, fileErr(ProblemTooLarge, "%d bytes", len(data))
	}
	if bytes.HasPrefix(data, cfbMagic) {
		// An encrypted OOXML document is an OLE compound file with the stream "EncryptedPackage"
		// (https://learn.microsoft.com/en-us/openspecs/office_file_formats/ms-offcrypto/ 2.3.4.4);
		// directory entry names are UTF-16LE.
		if bytes.Contains(data, utf16le("EncryptedPackage")) {
			return nil, fileErr(ProblemEncrypted, "encrypted package")
		}
		return nil, fileErr(ProblemLegacy, "OLE compound file")
	}
	zr, err := zip.NewReader(bytes.NewReader(data), int64(len(data)))
	if err != nil && !errors.Is(err, zip.ErrInsecurePath) {
		return nil, fileErr(ProblemNotPackage, "%v", err)
	}
	if len(zr.File) > l.Parts {
		return nil, fileErr(ProblemTooManyParts, "%d entries", len(zr.File))
	}
	p := &Package{limits: l, byName: map[string]*zip.File{}, edits: map[string][]byte{}, removed: map[string]bool{}, comment: zr.Comment}
	var declared uint64
	for _, f := range zr.File {
		if !validPartName(f.Name) {
			return nil, fileErr(ProblemPartName, "%q", f.Name)
		}
		if strings.HasSuffix(f.Name, "/") {
			continue
		}
		key := strings.ToLower("/" + f.Name)
		if _, dup := p.byName[key]; dup {
			return nil, fileErr(ProblemPartName, "%q repeats", f.Name)
		}
		p.byName[key] = f
		p.entries = append(p.entries, f)
		declared += f.UncompressedSize64
		if declared > l.UnpackedBytes {
			return nil, fileErr(ProblemTooLarge, "parts declare more than %d bytes", l.UnpackedBytes)
		}
		if f.UncompressedSize64 > ratioGrace && f.UncompressedSize64 > l.Ratio*f.CompressedSize64 {
			return nil, fileErr(ProblemRatio, "%s declares %d from %d bytes", f.Name, f.UncompressedSize64, f.CompressedSize64)
		}
	}
	ct, ok := p.byName["/[content_types].xml"]
	if !ok {
		return nil, fileErr(ProblemNotPackage, "no [Content_Types].xml")
	}
	b, err := p.readFile(ct)
	if err != nil {
		return nil, err
	}
	if p.types, err = parseContentTypes(b); err != nil {
		return nil, err
	}
	return p, nil
}

func utf16le(s string) []byte {
	out := make([]byte, 0, 2*len(s))
	for _, c := range []byte(s) {
		out = append(out, c, 0)
	}
	return out
}

// validPartName applies the part name rules of ISO/IEC 29500-2 6.2.2 to a ZIP entry name (which lacks the
// leading "/"): non-empty segments, none "." or ".." or ending in ".", no backslash. A trailing "/" marks a
// folder entry, which some ZIP tools write; it is skipped but its name is checked all the same.
func validPartName(name string) bool {
	if name == "" || strings.ContainsAny(name, "\\\x00") || strings.HasPrefix(name, "/") {
		return false
	}
	for _, seg := range strings.Split(strings.TrimSuffix(name, "/"), "/") {
		if seg == "" || seg == "." || seg == ".." || strings.HasSuffix(seg, ".") {
			return false
		}
	}
	return true
}

func (p *Package) Has(name string) bool {
	key := strings.ToLower(name)
	if p.removed[key] {
		return false
	}
	if _, ok := p.edits[key]; ok {
		return true
	}
	_, ok := p.byName[key]
	return ok
}

func (p *Package) Parts() []string {
	var out []string
	for _, f := range p.entries {
		if n := "/" + f.Name; !p.removed[strings.ToLower(n)] {
			out = append(out, n)
		}
	}
	for _, n := range p.added {
		if !p.removed[strings.ToLower(n)] {
			out = append(out, n)
		}
	}
	return out
}

func (p *Package) Read(name string) ([]byte, error) {
	key := strings.ToLower(name)
	if b, ok := p.edits[key]; ok && !p.removed[key] {
		return b, nil
	}
	f, ok := p.byName[key]
	if !ok || p.removed[key] {
		return nil, fileErr(ProblemMalformed, "no part %s", name)
	}
	return p.readFile(f)
}

func (p *Package) readFile(f *zip.File) ([]byte, error) {
	r, err := p.open(f)
	if err != nil {
		return nil, err
	}
	defer func() { _ = r.Close() }()
	return io.ReadAll(r)
}

func (p *Package) Open(name string) (io.ReadCloser, error) {
	key := strings.ToLower(name)
	if b, ok := p.edits[key]; ok {
		return io.NopCloser(bytes.NewReader(b)), nil
	}
	f, ok := p.byName[key]
	if !ok {
		return nil, fileErr(ProblemMalformed, "no part %s", name)
	}
	return p.open(f)
}

func (p *Package) open(f *zip.File) (io.ReadCloser, error) {
	rc, err := f.Open()
	if err != nil {
		return nil, fileErr(ProblemMalformed, "%s: %v", f.Name, err)
	}
	return &limitedPart{rc: rc, p: p, f: f}, nil
}

type limitedPart struct {
	rc   io.ReadCloser
	p    *Package
	f    *zip.File
	read uint64
}

func (l *limitedPart) Read(b []byte) (int, error) {
	n, err := l.rc.Read(b)
	if n > 0 {
		l.read += uint64(n)
		l.p.inflated += uint64(n)
	}
	if l.p.inflated > l.p.limits.UnpackedBytes {
		return n, fileErr(ProblemTooLarge, "parts inflate past %d bytes", l.p.limits.UnpackedBytes)
	}
	if l.read > ratioGrace && l.read > l.p.limits.Ratio*l.f.CompressedSize64 {
		return n, fileErr(ProblemRatio, "%s inflates past %d times", l.f.Name, l.p.limits.Ratio)
	}
	if err != nil && err != io.EOF {
		return n, fileErr(ProblemMalformed, "%s: %v", l.f.Name, err)
	}
	return n, err
}

func (l *limitedPart) Close() error { return l.rc.Close() }

func (p *Package) Write(name string, b []byte) {
	key := strings.ToLower(name)
	p.forgetRels(key)
	if _, ok := p.byName[key]; !ok {
		if _, ok := p.edits[key]; !ok || p.removed[key] {
			p.added = append(p.added, name)
		}
	}
	delete(p.removed, key)
	p.edits[key] = b
}

func (p *Package) Remove(name string) {
	key := strings.ToLower(name)
	p.forgetRels(key)
	p.removed[key] = true
	delete(p.edits, key)
	p.types.removeOverride(name)
}

// dosEpoch is 1980-01-01 as an MS-DOS date (day 1, month 1, years since 1980 = 0), the earliest a ZIP header
// holds (APPNOTE.TXT section 4.4.6).
const dosEpoch = 1<<5 | 1

var zipEpoch = time.Date(1980, 1, 1, 0, 0, 0, 0, time.UTC)

func normalHeader(name string, method uint16, crc uint32, compressed, size uint64) *zip.FileHeader {
	h := &zip.FileHeader{Name: name, Method: method, CRC32: crc, CompressedSize64: compressed, UncompressedSize64: size}
	h.ModifiedDate = dosEpoch //nolint:staticcheck // setting Modified instead makes zip.Writer add an extended-timestamp extra field
	return h
}

// NormalizeHeaders makes Save write every member's ZIP header with the time 1980-01-01 00:00, no comment, no
// extra fields, MS-DOS as the creating system and no external attributes, and no archive comment, as mat2 0.15.0
// does (libmat2/archive.py). It returns how many of the members Save will write, plus the archive comment, carried
// any of those.
func (p *Package) NormalizeHeaders() int {
	p.normalize = true
	n := 0
	if p.comment != "" {
		n++
	}
	for _, name := range p.Parts() {
		f := p.byName[strings.ToLower(name)]
		if f == nil {
			continue
		}
		h := f.FileHeader
		if !h.Modified.Equal(zipEpoch) || h.Comment != "" || len(h.Extra) > 0 || h.CreatorVersion>>8 != 0 || h.ExternalAttrs != 0 {
			n++
		}
	}
	return n
}

func (p *Package) Save() ([]byte, error) {
	p.Write("/[Content_Types].xml", p.types.marshal())
	var buf bytes.Buffer
	zw := zip.NewWriter(&buf)
	// One copy buffer for all unchanged members: io.Copy allocated 32 KiB per member, about 20% of the bytes
	// allocated while accepting revisions (bench/compare, pprof -sample_index=alloc_space).
	chunk := make([]byte, 32<<10)
	for _, name := range p.Parts() {
		key := strings.ToLower(name)
		if b, ok := p.edits[key]; ok {
			h := &zip.FileHeader{Name: name[1:], Method: zip.Deflate}
			if p.normalize {
				h = normalHeader(name[1:], zip.Deflate, 0, 0, 0)
			}
			w, err := zw.CreateHeader(h)
			if err != nil {
				return nil, err
			}
			if _, err := w.Write(b); err != nil {
				return nil, err
			}
			continue
		}
		f := p.byName[key]
		r, err := f.OpenRaw()
		if err != nil {
			return nil, err
		}
		hdr := f.FileHeader
		h := &hdr
		if p.normalize {
			h = normalHeader(h.Name, h.Method, h.CRC32, h.CompressedSize64, h.UncompressedSize64)
		}
		w, err := zw.CreateRaw(h)
		if err != nil {
			return nil, err
		}
		if _, err := io.CopyBuffer(w, r, chunk); err != nil {
			return nil, err
		}
	}
	if err := zw.Close(); err != nil {
		return nil, err
	}
	return buf.Bytes(), nil
}

func (p *Package) ContentType(name string) string { return p.types.of(name) }

func (p *Package) SetContentType(name, ct string) { p.types.setOverride(name, ct) }

func (p *Package) AddDefault(ext, ct string) { p.types.addDefault(ext, ct) }

func (p *Package) Main() (string, Kind, error) {
	rels, err := p.Rels("/")
	if err != nil {
		return "", KindOther, err
	}
	for _, r := range rels {
		if (r.Kind == "officeDocument" || r.Kind == "document") && !r.External {
			if !p.Has(r.Part) {
				return "", KindOther, fileErr(ProblemMalformed, "main part %s missing", r.Part)
			}
			return r.Part, kindOf(p.ContentType(r.Part)), nil
		}
	}
	return "", KindOther, fileErr(ProblemMalformed, "no main part")
}

func kindOf(ct string) Kind {
	ct = strings.ToLower(ct)
	switch {
	case strings.Contains(ct, "binary"):
		return KindOther
	case strings.Contains(ct, "wordprocessingml") || strings.Contains(ct, "ms-word"):
		return KindWord
	case strings.Contains(ct, "spreadsheetml") || strings.Contains(ct, "ms-excel"):
		return KindExcel
	case strings.Contains(ct, "presentationml") || strings.Contains(ct, "ms-powerpoint"):
		return KindPowerPoint
	case strings.Contains(ct, "ms-visio"):
		return KindVisio
	}
	return KindOther
}

func OpenKind(data []byte, l Limits, want Kind) (*Package, string, error) {
	p, err := OpenPackage(data, l)
	if err != nil {
		return nil, "", err
	}
	main, k, err := p.Main()
	if err != nil {
		return nil, "", err
	}
	if k != want {
		return nil, "", fileErr(ProblemKind, "main part %s is %s", main, p.ContentType(main))
	}
	return p, main, nil
}

// Rel is a relationship (ISO/IEC 29500-2 9.3). Kind is the last segment of its type URI, which is the same in
// the transitional, strict and Microsoft namespaces ("officeDocument", "image", "vbaProject"). Part is the
// resolved part name of an internal target.
type Rel struct {
	ID, Type, Kind, Target string
	External               bool
	Part                   string
}

func relsName(source string) string {
	if source == "/" {
		return "/_rels/.rels"
	}
	dir, base := path.Split(source)
	return dir + "_rels/" + base + ".rels"
}

// forgetRels drops the parsed relationships when a relationships part changes.
func (p *Package) forgetRels(key string) {
	if strings.HasSuffix(key, ".rels") {
		p.rels = nil
	}
}

// Rels parses a part's relationships once; reading a document asks for the main part's relationships once per
// kind, which a CPU profile of the readDocx cases showed as about 30% of its time (bench/compare, pprof).
func (p *Package) Rels(source string) ([]Rel, error) {
	if r, ok := p.rels[source]; ok {
		return slices.Clone(r), nil
	}
	out, err := p.parseRels(source)
	if err != nil {
		return nil, err
	}
	if p.rels == nil {
		p.rels = map[string][]Rel{}
	}
	p.rels[source] = out
	return slices.Clone(out), nil
}

func (p *Package) parseRels(source string) ([]Rel, error) {
	name := relsName(source)
	if !p.Has(name) {
		return nil, nil
	}
	b, err := p.Read(name)
	if err != nil {
		return nil, err
	}
	doc, err := ParseXML(b)
	if err != nil {
		return nil, err
	}
	var out []Rel
	for _, n := range doc.Root().Elems() {
		if n.Local != "Relationship" {
			continue
		}
		r := Rel{ID: n.Attr("", "Id"), Type: n.Attr("", "Type"), Target: n.Attr("", "Target")}
		r.Kind = r.Type[strings.LastIndexByte(r.Type, '/')+1:]
		r.External = strings.EqualFold(n.Attr("", "TargetMode"), "External")
		if !r.External {
			r.Part = resolve(source, r.Target)
		}
		out = append(out, r)
	}
	return out, nil
}

// resolve gives the part name a relative reference from the source part points to (ISO/IEC 29500-2 9.3.5).
func resolve(source, target string) string {
	if i := strings.IndexByte(target, '#'); i >= 0 {
		target = target[:i]
	}
	if strings.HasPrefix(target, "/") {
		return path.Clean(target)
	}
	base := "/"
	if source != "/" {
		base = path.Dir(source)
	}
	return path.Clean(path.Join(base, target))
}

func relTarget(source, target string) string {
	from := strings.Split(strings.Trim(path.Dir(source), "/"), "/")
	to := strings.Split(strings.Trim(target, "/"), "/")
	if from[0] == "" {
		from = nil
	}
	i := 0
	for i < len(from) && i < len(to)-1 && from[i] == to[i] {
		i++
	}
	var parts []string
	for range from[i:] {
		parts = append(parts, "..")
	}
	return strings.Join(append(parts, to[i:]...), "/")
}

func (p *Package) SaveRels(source string, rels []Rel) {
	name := relsName(source)
	if len(rels) == 0 {
		if p.Has(name) {
			p.Remove(name)
		}
		return
	}
	var b strings.Builder
	b.WriteString(`<?xml version="1.0" encoding="UTF-8" standalone="yes"?>` + "\n")
	b.WriteString(`<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">`)
	for _, r := range rels {
		b.WriteString(`<Relationship Id="` + escapeAttr(r.ID) + `" Type="` + escapeAttr(r.Type) + `" Target="` + escapeAttr(r.Target) + `"`)
		if r.External {
			b.WriteString(` TargetMode="External"`)
		}
		b.WriteString(`/>`)
	}
	b.WriteString(`</Relationships>`)
	p.Write(name, []byte(b.String()))
	if p.types.of(name) != relsCT {
		p.types.addDefault("rels", relsCT)
	}
}

const relsCT = "application/vnd.openxmlformats-package.relationships+xml"

func (p *Package) RelsByKind(source, kind string) ([]Rel, error) {
	rels, err := p.Rels(source)
	if err != nil {
		return nil, err
	}
	return slices.DeleteFunc(rels, func(r Rel) bool { return r.Kind != kind || r.External }), nil
}

type contentTypes struct {
	defaults  [][2]string
	overrides [][2]string
}

func parseContentTypes(b []byte) (contentTypes, error) {
	doc, err := ParseXML(b)
	if err != nil {
		return contentTypes{}, err
	}
	var ct contentTypes
	for _, n := range doc.Root().Elems() {
		switch n.Local {
		case "Default":
			ct.defaults = append(ct.defaults, [2]string{strings.ToLower(n.Attr("", "Extension")), n.Attr("", "ContentType")})
		case "Override":
			ct.overrides = append(ct.overrides, [2]string{n.Attr("", "PartName"), n.Attr("", "ContentType")})
		}
	}
	return ct, nil
}

func (c *contentTypes) of(name string) string {
	for _, o := range c.overrides {
		if strings.EqualFold(o[0], name) {
			return o[1]
		}
	}
	ext := strings.ToLower(strings.TrimPrefix(path.Ext(name), "."))
	for _, d := range c.defaults {
		if d[0] == ext {
			return d[1]
		}
	}
	return ""
}

func (c *contentTypes) setOverride(name, ct string) {
	for i, o := range c.overrides {
		if strings.EqualFold(o[0], name) {
			c.overrides[i][1] = ct
			return
		}
	}
	c.overrides = append(c.overrides, [2]string{name, ct})
}

func (c *contentTypes) removeOverride(name string) {
	c.overrides = slices.DeleteFunc(c.overrides, func(o [2]string) bool { return strings.EqualFold(o[0], name) })
}

func (c *contentTypes) addDefault(ext, ct string) {
	for _, d := range c.defaults {
		if d[0] == strings.ToLower(ext) {
			return
		}
	}
	c.defaults = append(c.defaults, [2]string{strings.ToLower(ext), ct})
}

func (c *contentTypes) marshal() []byte {
	var b strings.Builder
	b.WriteString(`<?xml version="1.0" encoding="UTF-8" standalone="yes"?>` + "\n")
	b.WriteString(`<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">`)
	for _, d := range c.defaults {
		b.WriteString(`<Default Extension="` + escapeAttr(d[0]) + `" ContentType="` + escapeAttr(d[1]) + `"/>`)
	}
	for _, o := range c.overrides {
		b.WriteString(`<Override PartName="` + escapeAttr(o[0]) + `" ContentType="` + escapeAttr(o[1]) + `"/>`)
	}
	b.WriteString(`</Types>`)
	return []byte(b.String())
}
