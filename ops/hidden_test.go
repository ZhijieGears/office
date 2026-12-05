package ops

import (
	"archive/zip"
	"bytes"
	"encoding/base64"
	"encoding/json"
	"os"
	"strconv"
	"strings"
	"testing"
)

func hiddenInput(t *testing.T, note string) []byte {
	t.Helper()
	return caseInput(t, "remove-hidden.json", note)
}

func caseInput(t *testing.T, file, note string) []byte {
	t.Helper()
	b, err := os.ReadFile("../tests/cases/" + file)
	if err != nil {
		t.Fatal(err)
	}
	var f struct {
		Cases []struct {
			Note  string `json:"note"`
			Input string `json:"input"`
		} `json:"cases"`
	}
	if err := json.Unmarshal(b, &f); err != nil {
		t.Fatal(err)
	}
	for _, c := range f.Cases {
		if strings.HasPrefix(c.Note, note) {
			data, err := base64.StdEncoding.DecodeString(c.Input)
			if err != nil {
				t.Fatal(err)
			}
			return data
		}
	}
	t.Fatalf("no case %q", note)
	return nil
}

var allKinds = []string{"metadata", "revisions", "comments", "hidden", "notes", "personal"}

func cleaned(t *testing.T, data []byte, kinds []string, randomize bool) *zip.Reader {
	t.Helper()
	r := RemoveHidden(data, DefaultLimits(), kinds, randomize)
	if !r.Valid {
		t.Fatalf("problems %v", r.Problems)
	}
	out, err := base64.StdEncoding.DecodeString(r.File.Value)
	if err != nil {
		t.Fatal(err)
	}
	z, err := zip.NewReader(bytes.NewReader(out), int64(len(out)))
	if err != nil {
		t.Fatal(err)
	}
	return z
}

func member(t *testing.T, z *zip.Reader, name string) string {
	t.Helper()
	f, err := z.Open(name)
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = f.Close() }()
	var b bytes.Buffer
	if _, err := b.ReadFrom(f); err != nil {
		t.Fatal(err)
	}
	return b.String()
}

func TestPersonalNormalizesEveryZIPHeader(t *testing.T) {
	for _, note := range []string{"a Word document", "a workbook", "a presentation"} {
		z := cleaned(t, hiddenInput(t, note), allKinds, false)
		if z.Comment != "" {
			t.Errorf("%s: archive comment %q", note, z.Comment)
		}
		for _, f := range z.File {
			h := f.FileHeader
			if !h.Modified.Equal(zipEpoch) || h.Comment != "" || len(h.Extra) > 0 || h.CreatorVersion>>8 != 0 || h.ExternalAttrs != 0 {
				t.Errorf("%s: %s keeps time %v comment %q extra %x creator %d attrs %d", note, h.Name,
					h.Modified, h.Comment, h.Extra, h.CreatorVersion>>8, h.ExternalAttrs)
			}
		}
	}
}

func TestWithoutPersonalZIPHeadersStay(t *testing.T) {
	z := cleaned(t, hiddenInput(t, "a Word document"), []string{"metadata"}, false)
	kept := false
	for _, f := range z.File {
		if f.Comment == "edited by Ana" {
			kept = true
		}
	}
	if !kept {
		t.Error("the member comment went without personal")
	}
}

func TestRemovedSettingsLeaveNoUses(t *testing.T) {
	z := cleaned(t, hiddenInput(t, "a workbook"), allKinds, false)
	if s := member(t, z, "xl/worksheets/sheet1.xml"); strings.Contains(s, "r:id") || !strings.Contains(s, "<pageSetup") {
		t.Errorf("pageSetup should stay without its r:id: %s", s)
	}
	z = cleaned(t, hiddenInput(t, "a presentation"), allKinds, false)
	pres := member(t, z, "ppt/presentation.xml")
	if strings.Contains(pres, "custDataLst") || strings.Contains(pres, "p:tags") {
		t.Errorf("tags left in the presentation: %s", pres)
	}
	if strings.Contains(pres, `<p14:sldId id="257"/>`) || !strings.Contains(pres, `<p14:sldId id="256"/>`) {
		t.Errorf("the section should list only the slide left: %s", pres)
	}
	if props := member(t, z, "ppt/presProps.xml"); strings.Contains(props, "showPr") || strings.Contains(props, "clrMru") {
		t.Errorf("presentation properties not emptied: %s", props)
	}
}

func attrInts(t *testing.T, s, local, attr string) []uint64 {
	t.Helper()
	doc, err := ParseXML([]byte(s))
	if err != nil {
		t.Fatal(err)
	}
	var out []uint64
	doc.Walk(func(n *Node) bool {
		if n.Kind == ElemNode && n.Local == local {
			v, err := strconv.ParseUint(n.Attr("", attr), 10, 64)
			if err != nil {
				t.Fatalf("%s/@%s: %v", local, attr, err)
			}
			out = append(out, v)
		}
		return true
	})
	return out
}

func TestRandomizeIDsKeepsRangesOrderAndSections(t *testing.T) {
	data := hiddenInput(t, "a presentation")
	a := cleaned(t, data, []string{"comments"}, true)
	b := cleaned(t, data, []string{"comments"}, true)
	presA := member(t, a, "ppt/presentation.xml")
	slides := attrInts(t, presA, "sldId", "id")
	if len(slides) != 4 || slides[0] != slides[2] || slides[1] != slides[3] {
		t.Fatalf("slide and section IDs %v", slides)
	}
	if slides[0] < 256 || slides[1] > 1<<31-1 || slides[0] >= slides[1] {
		t.Errorf("slide IDs %v out of range or order", slides)
	}
	master := attrInts(t, presA, "sldMasterId", "id")
	layout := attrInts(t, member(t, a, "ppt/slideMasters/slideMaster1.xml"), "sldLayoutId", "id")
	if len(master) != 1 || len(layout) != 1 || master[0] < 1<<31 || layout[0] > 1<<32-1 || master[0] >= layout[0] {
		t.Errorf("master %v and layout %v IDs out of range or order", master, layout)
	}
	c1 := attrInts(t, member(t, a, "ppt/slides/slide1.xml"), "creationId", "val")
	c2 := attrInts(t, member(t, a, "ppt/slides/slide2.xml"), "creationId", "val")
	if len(c1) != 1 || len(c2) != 1 || c1[0] == 1234567 || c2[0] == 7654321 || c1[0] == c2[0] || c1[0] > 1<<32-1 {
		t.Errorf("creation IDs %v %v", c1, c2)
	}
	if presA == member(t, b, "ppt/presentation.xml") {
		t.Error("two runs gave the same IDs")
	}
	if p := member(t, cleaned(t, data, []string{"comments"}, false), "ppt/presentation.xml"); !strings.Contains(p, `<p:sldId id="256"`) {
		t.Errorf("IDs changed without randomizeIds: %s", p)
	}
}

func TestRandomizeIDsReplacesNsid(t *testing.T) {
	doc := caseInput(t, "read-docx.json", "")
	z := cleaned(t, doc, []string{"comments"}, true)
	n := member(t, z, "word/numbering.xml")
	if strings.Contains(n, `w:val="11111111"`) || !strings.Contains(n, "<w:nsid w:val=") {
		t.Errorf("nsid not replaced: %s", n)
	}
}
