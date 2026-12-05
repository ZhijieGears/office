package office

import (
	"context"
	_ "embed"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"net/http"

	gearkit "github.com/ZhijieGears/gearkit/go"

	"github.com/ZhijieGears/office/gen"
	"github.com/ZhijieGears/office/ops"
)

//go:embed gear.yaml
var Manifest []byte

type Gear struct {
	limits ops.Limits
}

var _ gen.Handler = (*Gear)(nil)

func New(dataDir string, c gearkit.Config) (*Gear, *gearkit.Units, error) {
	units := gearkit.NewUnits(c)
	if _, err := units.Data(dataDir, Manifest); err != nil {
		return nil, nil, err
	}
	l, err := limitsOf(c)
	if err != nil {
		return nil, nil, err
	}
	g := &Gear{limits: l}
	if err := units.Start(); err != nil {
		return nil, nil, err
	}
	return g, units, nil
}

func limitsOf(c gearkit.Config) (ops.Limits, error) {
	l := ops.DefaultLimits()
	if len(c.Raw) == 0 {
		return l, nil
	}
	var raw struct {
		Limits *ops.Limits `json:"limits"`
	}
	raw.Limits = &l
	if err := json.Unmarshal(c.Raw, &raw); err != nil {
		return l, fmt.Errorf("config: %w", err)
	}
	switch {
	case l.FileBytes < 1 || l.FileBytes > 100<<20:
		return l, errors.New("config: limits.file_bytes must be 1 to 104857600")
	case l.UnpackedBytes < 1 || l.UnpackedBytes > 4<<30:
		return l, errors.New("config: limits.unpacked_bytes must be 1 to 4294967296")
	case l.Parts < 1 || l.Parts > 100000:
		return l, errors.New("config: limits.parts must be 1 to 100000")
	case l.Ratio < 1 || l.Ratio > 1100:
		return l, errors.New("config: limits.ratio must be 1 to 1100")
	}
	return l, nil
}

func Open(dataDir string, c gearkit.Config) (http.Handler, error) {
	g, _, err := New(dataDir, c)
	if err != nil {
		return nil, err
	}
	return Handler(g)
}

func Handler(g *Gear) (http.Handler, error) {
	return gen.NewServer(g,
		gen.WithErrorHandler(gearkit.ErrorHandler),
		gen.WithNotFound(gearkit.NotFound),
		gen.WithMethodNotAllowed(gearkit.MethodNotAllowed),
	)
}

func decode(f gen.File) ([]byte, gen.FileProblem) {
	b, err := base64.StdEncoding.DecodeString(string(f))
	if err != nil {
		return nil, ops.ProblemNotPackage
	}
	return b, ""
}

func invalid(p gen.FileProblem) []gen.FileProblem { return []gen.FileProblem{p} }

func (g *Gear) ReadDocx(_ context.Context, req *gen.ReadDocxRequest) (*gen.ReadDocxOK, error) {
	out := make([]gen.DocxResult, len(req.Files))
	for i, f := range req.Files {
		b, p := decode(f)
		if p != "" {
			out[i] = gen.DocxResult{Problems: invalid(p)}
			continue
		}
		out[i] = ops.ReadDocx(b, g.limits, req.Images.Or(false))
	}
	return &gen.ReadDocxOK{Results: out}, nil
}

func (g *Gear) ReadXlsx(_ context.Context, req *gen.ReadXlsxRequest) (*gen.ReadXlsxOK, error) {
	o := ops.XlsxOptions{Sheets: req.Sheets, First: 1, Formulas: req.Formulas.Or(true), Styles: req.Styles.Or(false)}
	if req.Rows.Set {
		o.First = req.Rows.Value.First.Or(1)
		o.Count = req.Rows.Value.Count.Or(0)
	}
	out := make([]gen.XlsxResult, len(req.Files))
	for i, f := range req.Files {
		b, p := decode(f)
		if p != "" {
			out[i] = gen.XlsxResult{Problems: invalid(p)}
			continue
		}
		out[i] = ops.ReadXlsx(b, g.limits, o)
	}
	return &gen.ReadXlsxOK{Results: out}, nil
}

func (g *Gear) ReadPptx(_ context.Context, req *gen.ReadPptxRequest) (*gen.ReadPptxOK, error) {
	out := make([]gen.PptxResult, len(req.Files))
	for i, f := range req.Files {
		b, p := decode(f)
		if p != "" {
			out[i] = gen.PptxResult{Problems: invalid(p)}
			continue
		}
		out[i] = ops.ReadPptx(b, g.limits, req.Images.Or(false))
	}
	return &gen.ReadPptxOK{Results: out}, nil
}

func (g *Gear) ReadVsdx(_ context.Context, req *gen.FilesRequest) (*gen.ReadVsdxOK, error) {
	out := make([]gen.VsdxResult, len(req.Files))
	for i, f := range req.Files {
		b, p := decode(f)
		if p != "" {
			out[i] = gen.VsdxResult{Problems: invalid(p)}
			continue
		}
		out[i] = ops.ReadVsdx(b, g.limits)
	}
	return &gen.ReadVsdxOK{Results: out}, nil
}

func (g *Gear) AcceptRevisions(_ context.Context, req *gen.FilesRequest) (*gen.AcceptRevisionsOK, error) {
	out := make([]gen.AcceptResult, len(req.Files))
	for i, f := range req.Files {
		b, p := decode(f)
		if p != "" {
			out[i] = gen.AcceptResult{Problems: invalid(p)}
			continue
		}
		out[i] = ops.AcceptRevisions(b, g.limits)
	}
	return &gen.AcceptRevisionsOK{Results: out}, nil
}

func (g *Gear) ComposeDocx(_ context.Context, req *gen.ComposeRequest) (*gen.ComposeResult, error) {
	base, p := decode(req.Base)
	if p != "" {
		return &gen.ComposeResult{Problems: []gen.InputProblem{{File: 0, Problem: p}}}, nil
	}
	parts := make([]ops.ComposePart, len(req.Parts))
	for i, part := range req.Parts {
		if part.Marker.Set && part.Break.Set {
			return nil, &ops.RequestError{Detail: fmt.Sprintf("parts[%d]: break does not go with marker", i)}
		}
		b, p := decode(part.File)
		if p != "" {
			return &gen.ComposeResult{Problems: []gen.InputProblem{{File: i + 1, Problem: p}}}, nil
		}
		parts[i] = ops.ComposePart{File: b, Marker: part.Marker.Or(""), Break: string(part.Break.Or(gen.ComposeRequestPartsItemBreakPage))}
	}
	res := ops.ComposeDocx(base, parts, g.limits)
	return &res, nil
}

func (g *Gear) SplitDocx(_ context.Context, req *gen.SplitRequest) (*gen.SplitResult, error) {
	b, p := decode(req.File)
	if p != "" {
		return &gen.SplitResult{Problems: invalid(p)}, nil
	}
	res := ops.SplitDocx(b, string(req.At), req.Level.Or(1), g.limits)
	return &res, nil
}

func (g *Gear) Sanitize(_ context.Context, req *gen.SanitizeRequest) (*gen.SanitizeOK, error) {
	kinds := []string{"macros", "external", "embedded"}
	if req.Remove != nil {
		kinds = kinds[:0]
		for _, k := range req.Remove {
			kinds = append(kinds, string(k))
		}
	}
	out := make([]gen.CleanResult, len(req.Files))
	for i, f := range req.Files {
		b, p := decode(f)
		if p != "" {
			out[i] = gen.CleanResult{Problems: invalid(p)}
			continue
		}
		out[i] = ops.Sanitize(b, g.limits, kinds)
	}
	return &gen.SanitizeOK{Results: out}, nil
}

func (g *Gear) RemoveHidden(_ context.Context, req *gen.RemoveHiddenRequest) (*gen.RemoveHiddenOK, error) {
	kinds := []string{"metadata", "revisions", "comments", "hidden", "notes", "personal"}
	if req.Remove != nil {
		kinds = kinds[:0]
		for _, k := range req.Remove {
			kinds = append(kinds, string(k))
		}
	}
	out := make([]gen.CleanResult, len(req.Files))
	for i, f := range req.Files {
		b, p := decode(f)
		if p != "" {
			out[i] = gen.CleanResult{Problems: invalid(p)}
			continue
		}
		out[i] = ops.RemoveHidden(b, g.limits, kinds, req.RandomizeIds.Or(false))
	}
	return &gen.RemoveHiddenOK{Results: out}, nil
}

func (g *Gear) NewError(ctx context.Context, err error) *gen.ProblemStatusCode {
	var p gearkit.Problem
	if re := (*ops.RequestError)(nil); errors.As(err, &re) {
		p = gearkit.Problem{Status: http.StatusBadRequest, Code: gearkit.CodeInvalidRequest, Detail: re.Detail}
	} else {
		p = gearkit.ProblemFor(ctx, err)
	}
	return &gen.ProblemStatusCode{StatusCode: p.Status, Response: gen.Problem{
		Type: "about:blank", Status: p.Status, Code: p.Code, Retryable: p.Retryable,
		Detail: gen.NewOptString(p.Detail),
	}}
}
