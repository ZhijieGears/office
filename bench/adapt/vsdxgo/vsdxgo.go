package vsdxgo

import (
	"archive/zip"
	"encoding/base64"
	"errors"
	"sort"
	"strings"

	"github.com/wijnberg-net/vsdx-go/vsdx"
)

type datum struct {
	Name  string `json:"name"`
	Label string `json:"label"`
	Value string `json:"value"`
}

type shape struct {
	ID     string  `json:"id"`
	Parent string  `json:"parent,omitempty"`
	Name   string  `json:"name"`
	Master string  `json:"master,omitempty"`
	Text   string  `json:"text"`
	Data   []datum `json:"data,omitempty"`
}

type connect struct {
	From string `json:"from"`
	To   string `json:"to"`
}

type page struct {
	Name       string    `json:"name"`
	Background bool      `json:"background"`
	Shapes     []shape   `json:"shapes"`
	Connects   []connect `json:"connects"`
}

type result struct {
	Valid    bool     `json:"valid"`
	Problems []string `json:"problems"`
	Pages    []page   `json:"pages"`
}

func invalid(p string) map[string]any { return map[string]any{"valid": false, "problems": []string{p}} }

func problemOf(err error) string {
	if errors.Is(err, zip.ErrFormat) {
		return "not_package"
	}
	return "malformed"
}

// Prepare takes the file out of a case, outside the timing.
func Prepare(c map[string]any) any { return c["input"] }

// ReadVsdx reads a case's drawing with vsdx-go v1.2.0 into the contract's result through its API: OpenBytes,
// Page.Name, IsBackgroundPage, ChildShapes, Connects, Shape.Text and DataProperties (both follow the master).
// DataProperties is a map keyed by label, so the rows come out sorted by name, not in the order of the sheet.
func ReadVsdx(file any) any {
	in, _ := file.(string)
	data, err := base64.StdEncoding.DecodeString(in)
	if err != nil {
		return invalid("not_package")
	}
	v, err := vsdx.OpenBytes(data)
	if err != nil {
		return invalid(problemOf(err))
	}
	masters := map[string]string{}
	for _, m := range v.MasterPages {
		masters[m.PageID()] = m.Name()
	}
	res := result{Valid: true, Problems: []string{}, Pages: []page{}}
	for _, p := range v.Pages {
		out := page{Name: p.Name(), Background: p.IsBackgroundPage(), Shapes: []shape{}, Connects: []connect{}}
		var walk func(list []*vsdx.Shape, parent string)
		walk = func(list []*vsdx.Shape, parent string) {
			for _, s := range list {
				sh := shape{ID: s.ID, Parent: parent, Name: s.ShapeName, Master: masters[s.MasterPageID], Text: s.Text()}
				for _, d := range s.DataProperties() {
					sh.Data = append(sh.Data, datum{Name: d.Name, Label: d.Label, Value: d.Value()})
				}
				sort.Slice(sh.Data, func(i, j int) bool { return strings.Compare(sh.Data[i].Name, sh.Data[j].Name) < 0 })
				out.Shapes = append(out.Shapes, sh)
				walk(s.ChildShapes(), s.ID)
			}
		}
		walk(p.ChildShapes(), "")
		for _, k := range p.Connects() {
			out.Connects = append(out.Connects, connect{From: k.FromID, To: k.ToID})
		}
		res.Pages = append(res.Pages, out)
	}
	return res
}
