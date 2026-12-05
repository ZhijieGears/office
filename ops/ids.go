package ops

import (
	"crypto/rand"
	"encoding/binary"
	"fmt"
	"slices"
	"strconv"
)

// randomizeIDs replaces the identifiers Office copies from document to document with random ones, as mat2 0.15.0
// randomizes p14:creationId and p:sldMasterId (libmat2/office.py), within the ranges the schema allows.
func (c *cleaner) randomizeIDs() error {
	switch c.kind {
	case KindWord:
		return c.randomNsids()
	case KindPowerPoint:
		return c.randomSlideIDs()
	case KindExcel, KindVisio, KindOther:
	}
	return nil
}

// w:nsid is a ST_LongHexNumber, four bytes written as eight hex digits (ECMA-376 Part 1, WordprocessingML
// numbering: nsid).
func (c *cleaner) randomNsids() error {
	part, err := c.story("numbering")
	if err != nil || part == "" {
		return err
	}
	t, err := c.tree(part)
	if err != nil {
		return err
	}
	ns := t.Find(NsW, "nsid")
	for i, v := range distinct(len(ns), 0, 1<<32-1) {
		ns[i].SetAttr(ns[i].Prefix, "val", NsW, fmt.Sprintf("%08X", v))
	}
	return nil
}

// Slide IDs are 256 to 2147483647, slide master and slide layout IDs 2147483648 to 4294967295 and unique across
// masters and layouts together (ECMA-376 Part 1, PresentationML schema: ST_SlideId, ST_SlideMasterId,
// ST_SlideLayoutId); the sections of p14:sectionLst list slides by slide ID; p14:creationId is a 32-bit value.
func (c *cleaner) randomSlideIDs() error {
	pres, err := c.tree(c.main)
	if err != nil {
		return err
	}
	rels, err := c.relsOf(c.main)
	if err != nil {
		return err
	}
	slides := pres.Root().Path(NsP, "sldIdLst").Elems()
	moved := renumber(slides, "", 256, 1<<31-1)
	for _, s := range pres.Find(NsP14, "sldId") {
		if v, ok := moved[s.Attr("", "id")]; ok {
			s.SetAttr("", "id", "", v)
		}
	}
	masters := pres.Root().Path(NsP, "sldMasterIdLst").Elems()
	var creations []*Node
	for _, r := range rels {
		if r.External || !c.p.Has(r.Part) {
			continue
		}
		switch r.Kind {
		case "slideMaster":
			t, err := c.tree(r.Part)
			if err != nil {
				return err
			}
			masters = append(masters, t.Root().Path(NsP, "sldLayoutIdLst").Elems()...)
		case "slide":
			t, err := c.tree(r.Part)
			if err != nil {
				return err
			}
			creations = append(creations, t.Find(NsP14, "creationId")...)
		}
	}
	renumber(masters, "", 1<<31, 1<<32-1)
	for i, v := range distinct(len(creations), 0, 1<<32-1) {
		creations[i].SetAttr("", "val", "", strconv.FormatUint(v, 10))
	}
	return nil
}

func renumber(els []*Node, space string, lo, hi uint64) map[string]string {
	order := slices.Clone(els)
	slices.SortStableFunc(order, func(a, b *Node) int {
		x, _ := strconv.ParseUint(a.Attr(space, "id"), 10, 64)
		y, _ := strconv.ParseUint(b.Attr(space, "id"), 10, 64)
		switch {
		case x < y:
			return -1
		case x > y:
			return 1
		}
		return 0
	})
	vals := distinct(len(order), lo, hi)
	slices.Sort(vals)
	moved := map[string]string{}
	for i, e := range order {
		v := strconv.FormatUint(vals[i], 10)
		moved[e.Attr(space, "id")] = v
		e.SetAttr("", "id", space, v)
	}
	return moved
}

func distinct(n int, lo, hi uint64) []uint64 {
	seen := map[uint64]bool{}
	out := make([]uint64, 0, n)
	span := hi - lo + 1
	var b [8]byte
	for len(out) < n {
		if _, err := rand.Read(b[:]); err != nil {
			panic(err) // unreachable: crypto/rand.Read never returns an error since Go 1.24 (crypto/rand docs)
		}
		v := lo + binary.LittleEndian.Uint64(b[:])%span
		if !seen[v] {
			seen[v] = true
			out = append(out, v)
		}
	}
	return out
}
