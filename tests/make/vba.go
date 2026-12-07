package main

import (
	"bytes"
	"cmp"
	"encoding/binary"
	"fmt"
	"math/bits"
	"slices"
	"strings"
	"unicode/utf16"
)

// module is one VBA module: its name, the VB_Base attribute of a document module (ThisDocument, ThisWorkbook: type
// 0x0022 of [MS-OVBA] section 2.3.4.2.3.2.8; empty for a procedural module) and its source.
type module struct {
	name, base, code string
}

// vbaProject is a vbaProject.bin as Office writes it: an OLE compound file ([MS-CFB]) holding the PROJECT and
// PROJECTwm streams and a VBA storage with _VBA_PROJECT, the compressed dir stream and one compressed stream per
// module ([MS-OVBA] sections 2.2 and 2.3), built from the records of section 2.3.4.2 so that a VBA reader such as olevba
// finds the project and its source. _VBA_PROJECT has version 0xFFFF and no performance cache (section 2.3.4.1), as for a
// project Office has not compiled yet; Office recompiles it from the source on open.
func vbaProject(id string, modules ...module) []byte {
	var dir, project, names bytes.Buffer
	rec := func(id uint16, data []byte) {
		_ = binary.Write(&dir, binary.LittleEndian, id)
		_ = binary.Write(&dir, binary.LittleEndian, uint32(len(data)))
		dir.Write(data)
	}
	u32 := func(v uint32) []byte { return binary.LittleEndian.AppendUint32(nil, v) }
	u16 := func(v uint16) []byte { return binary.LittleEndian.AppendUint16(nil, v) }
	// PROJECTINFORMATION ([MS-OVBA] section 2.3.4.2.1): 32-bit Windows, LCID and LCIDINVOKE en-US, code page 1252,
	// the name, empty doc string and help file (each with its second form), help context, lib flags, version 1.0
	// (whose Reserved field, where other records have a size, is 4 although 6 bytes follow) and no constants.
	rec(0x0001, u32(1))
	rec(0x0002, u32(0x409))
	rec(0x0014, u32(0x409))
	rec(0x0003, u16(1252))
	rec(0x0004, []byte("VBAProject"))
	rec(0x0005, nil)
	rec(0x0040, nil)
	rec(0x0006, nil)
	rec(0x003D, nil)
	rec(0x0007, u32(0))
	rec(0x0008, u32(0))
	dir.Write(slices.Concat(u16(0x0009), u32(4), u32(1), u16(0)))
	rec(0x000C, nil)
	rec(0x003C, nil)
	// PROJECTREFERENCES ([MS-OVBA] section 2.3.4.2.2): OLE Automation, which every project Office writes refers to.
	rec(0x0016, []byte("stdole"))
	rec(0x003E, utf16le("stdole"))
	libid := []byte(`*\G{00020430-0000-0000-C000-000000000046}#2.0#0#C:\Windows\System32\stdole2.tlb#OLE Automation`)
	rec(0x000D, slices.Concat(u32(uint32(len(libid))), libid, u32(0), u16(0)))
	// PROJECTMODULES ([MS-OVBA] section 2.3.4.2.3): the count, the cookie, then per module its name (twice), stream
	// name (twice; the module's), empty doc string, offset 0 (the source starts the stream, there is no performance
	// cache), help context, cookie, type (procedural or document) and terminator; then the terminator of dir.
	rec(0x000F, u16(uint16(len(modules))))
	rec(0x0013, u16(0xFFFF))
	streams := []stream{
		{"PROJECT", nil},
		{"PROJECTwm", nil},
		{"VBA/_VBA_PROJECT", []byte{0xCC, 0x61, 0xFF, 0xFF, 0x00, 0x00, 0x00}},
	}
	fmt.Fprintf(&project, "ID=\"%s\"\r\n", id)
	for _, md := range modules {
		rec(0x0019, []byte(md.name))
		rec(0x0047, utf16le(md.name))
		rec(0x001A, []byte(md.name))
		rec(0x0032, utf16le(md.name))
		rec(0x001C, nil)
		rec(0x0048, nil)
		rec(0x0031, u32(0))
		rec(0x001E, u32(0))
		rec(0x002C, u16(0xFFFF))
		typ, attrs := uint16(0x0021), ""
		if md.base != "" {
			typ = 0x0022
			attrs = "Attribute VB_Base = \"" + md.base + "\"\r\nAttribute VB_GlobalNameSpace = False\r\n" +
				"Attribute VB_Creatable = False\r\nAttribute VB_PredeclaredId = True\r\nAttribute VB_Exposed = True\r\n" +
				"Attribute VB_TemplateDerived = False\r\nAttribute VB_Customizable = True\r\n"
			fmt.Fprintf(&project, "Document=%s/&H00000000\r\n", md.name)
		} else {
			fmt.Fprintf(&project, "Module=%s\r\n", md.name)
		}
		rec(typ, nil)
		rec(0x002B, nil)
		src := "Attribute VB_Name = \"" + md.name + "\"\r\n" + attrs + strings.ReplaceAll(md.code, "\n", "\r\n")
		streams = append(streams, stream{"VBA/" + md.name, ovbaCompress([]byte(src))})
		names.WriteString(md.name)
		names.WriteByte(0)
		names.Write(utf16le(md.name))
		names.Write([]byte{0, 0})
	}
	rec(0x0010, nil)
	streams = append(streams, stream{"VBA/dir", ovbaCompress(dir.Bytes())})
	// PROJECT ([MS-OVBA] section 2.3.1): the protection state, password and visibility are encrypted by section 2.4.3 with the project's ID:
	// not protected, no password, visible.
	fmt.Fprintf(&project, "Name=\"VBAProject\"\r\nHelpContextID=\"0\"\r\nVersionCompatible32=\"393222000\"\r\n"+
		"CMG=\"%X\"\r\nDPB=\"%X\"\r\nGC=\"%X\"\r\n\r\n[Host Extender Info]\r\n"+
		"&H00000001={3832D640-CF90-11CF-8E43-00A0C911005A};VBE;&H00000000\r\n\r\n[Workspace]\r\n",
		ovbaEncrypt(id, 0x11, u32(0)), ovbaEncrypt(id, 0x22, []byte{0}), ovbaEncrypt(id, 0x33, []byte{0xFF}))
	for _, md := range modules {
		fmt.Fprintf(&project, "%s=0, 0, 0, 0, C\r\n", md.name)
	}
	streams[0].data = project.Bytes()
	names.Write([]byte{0, 0})
	streams[1].data = names.Bytes()
	return compoundFile(streams)
}

func utf16le(s string) []byte {
	var b []byte
	for _, u := range utf16.Encode([]rune(s)) {
		b = binary.LittleEndian.AppendUint16(b, u)
	}
	return b
}

// ovbaCompress is the compression of [MS-OVBA] sections 2.4.1.3.6 to 2.4.1.3.19: the signature byte, then a chunk per 4096
// bytes, each a run of flag bytes and up to eight tokens, a literal byte or a copy token pointing back at the
// longest earlier match of at least 3 bytes.
func ovbaCompress(data []byte) []byte {
	out := []byte{0x01}
	for start := 0; start < len(data); start += 4096 {
		d := data[start:min(start+4096, len(data))]
		var body []byte
		for pos := 0; pos < len(d); {
			flag := len(body)
			body = append(body, 0)
			for bit := 0; bit < 8 && pos < len(d); bit++ {
				// CopyToken Help ([MS-OVBA] section 2.4.1.3.19.1): the bits of the offset grow with the position in the chunk.
				bitCount := 4
				if pos > 0 {
					bitCount = max(bits.Len(uint(pos-1)), 4)
				}
				maxLen := 0xFFFF>>bitCount + 3
				best, bestLen := 0, 0
				for c := pos - 1; c >= 0; c-- {
					n := 0
					for pos+n < len(d) && n < maxLen && d[c+n] == d[pos+n] {
						n++
					}
					if n > bestLen {
						best, bestLen = c, n
					}
				}
				if bestLen < 3 {
					body = append(body, d[pos])
					pos++
					continue
				}
				body = binary.LittleEndian.AppendUint16(body, uint16((pos-best-1)<<(16-bitCount)|(bestLen-3)))
				body[flag] |= 1 << bit
				pos += bestLen
			}
		}
		if len(body) > 4096 {
			panic("ovbaCompress: a chunk that does not compress would be stored raw (2.4.1.3.10); not needed here")
		}
		out = binary.LittleEndian.AppendUint16(out, uint16(len(body)+2-3)|0b011<<12|1<<15)
		out = append(out, body...)
	}
	return out
}

// ovbaEncrypt is the data encryption of [MS-OVBA] section 2.4.3.2, with seed as the random byte it starts from, so the
// output stays the same on every run.
func ovbaEncrypt(projectID string, seed byte, data []byte) []byte {
	var key byte
	for i := range len(projectID) {
		key += projectID[i]
	}
	const version = 2
	out := []byte{seed, seed ^ version, seed ^ key}
	unenc1, enc1, enc2 := key, out[2], out[1]
	put := func(b byte) {
		e := b ^ (enc2 + unenc1)
		out = append(out, e)
		enc2, enc1, unenc1 = enc1, e, b
	}
	for range (seed & 6) / 2 {
		put(0)
	}
	for _, b := range binary.LittleEndian.AppendUint32(nil, uint32(len(data))) {
		put(b)
	}
	for _, b := range data {
		put(b)
	}
	return out
}

type stream struct {
	path string
	data []byte
}

// compoundFile writes streams of under 4096 bytes into a version 3 compound file ([MS-CFB]): the header, one FAT
// sector, the directory, one MiniFAT sector and the mini stream that holds every stream's data. Every directory
// entry is black, which [MS-CFB] section 2.6.4 allows ("the simplest implementation ... mark every node as black"), and the siblings
// of a storage form a balanced binary tree in the order of that section (shorter names first, then by upper case).
func compoundFile(streams []stream) []byte {
	const sector, mini, free, end, fatSect, none = 512, 64, 0xFFFFFFFF, 0xFFFFFFFE, 0xFFFFFFFD, 0xFFFFFFFF
	type entry struct {
		name     string
		kind     byte
		children []int
		start    uint32
		size     uint32
		left     uint32
		right    uint32
		child    uint32
	}
	entries := []*entry{{name: "Root Entry", kind: 5}}
	find := func(parent int, name string, kind byte) int {
		for _, c := range entries[parent].children {
			if entries[c].name == name {
				return c
			}
		}
		entries = append(entries, &entry{name: name, kind: kind})
		entries[parent].children = append(entries[parent].children, len(entries)-1)
		return len(entries) - 1
	}
	var ministream []byte
	var minifat []uint32
	for _, s := range streams {
		if len(s.data) >= 4096 {
			panic("compoundFile: " + s.path + " needs regular sectors; not needed here")
		}
		at := 0
		path := strings.Split(s.path, "/")
		for _, p := range path[:len(path)-1] {
			at = find(at, p, 1)
		}
		e := entries[find(at, path[len(path)-1], 2)]
		e.start, e.size = uint32(len(minifat)), uint32(len(s.data))
		n := (len(s.data) + mini - 1) / mini
		for i := range n {
			next := uint32(len(minifat) + 1)
			if i == n-1 {
				next = end
			}
			minifat = append(minifat, next)
		}
		ministream = append(ministream, s.data...)
		ministream = append(ministream, make([]byte, n*mini-len(s.data))...)
	}
	var tree func(ids []int) uint32
	tree = func(ids []int) uint32 {
		if len(ids) == 0 {
			return none
		}
		mid := len(ids) / 2
		e := entries[ids[mid]]
		e.left, e.right = tree(ids[:mid]), tree(ids[mid+1:])
		return uint32(ids[mid])
	}
	for _, e := range entries {
		ids := slices.Clone(e.children)
		slices.SortFunc(ids, func(a, b int) int {
			x, y := entries[a].name, entries[b].name
			return cmp.Or(cmp.Compare(len(utf16.Encode([]rune(x))), len(utf16.Encode([]rune(y)))),
				strings.Compare(strings.ToUpper(x), strings.ToUpper(y)))
		})
		e.child = tree(ids)
	}
	root := entries[0]
	root.left, root.right = none, none
	dirSectors := (len(entries)*128 + sector - 1) / sector
	miniSectors := (len(ministream) + sector - 1) / sector
	// Sector 0 is the FAT, then the directory, the MiniFAT and the mini stream. Object types ([MS-CFB] section
	// 2.6.1): 1 storage, 2 stream, 5 root.
	fat := []uint32{fatSect}
	chain := func(n int) uint32 {
		first := uint32(len(fat))
		for i := range n {
			if i == n-1 {
				fat = append(fat, end)
			} else {
				fat = append(fat, uint32(len(fat)+1))
			}
		}
		return first
	}
	dirStart, minifatStart, ministreamStart := chain(dirSectors), chain(1), chain(miniSectors)
	if len(fat) > sector/4 || len(minifat) > sector/4 {
		panic("compoundFile: more than one FAT or MiniFAT sector; not needed here")
	}
	root.start, root.size = ministreamStart, uint32(len(ministream))
	le := binary.LittleEndian
	// The header ([MS-CFB] section 2.2): signature, CLSID, version 3.62, byte order, sector shifts, reserved,
	// directory sectors (0 in version 3), FAT sectors, first directory sector, transaction signature, mini stream
	// cutoff, first MiniFAT sector and their count, no DIFAT sectors, and the DIFAT whose first entry is the FAT
	// sector. A directory entry ([MS-CFB] section 2.6.1) is its name, the name's length, type, color (1 black),
	// siblings, child, CLSID, state bits, creation and modification times, start and size.
	var b []byte
	b = append(b, 0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1)
	b = append(b, make([]byte, 16)...)
	b = le.AppendUint16(b, 0x003E)
	b = le.AppendUint16(b, 0x0003)
	b = le.AppendUint16(b, 0xFFFE)
	b = le.AppendUint16(b, 9)
	b = le.AppendUint16(b, 6)
	b = append(b, make([]byte, 6)...)
	b = le.AppendUint32(b, 0)
	b = le.AppendUint32(b, 1)
	b = le.AppendUint32(b, dirStart)
	b = le.AppendUint32(b, 0)
	b = le.AppendUint32(b, 4096)
	b = le.AppendUint32(b, minifatStart)
	b = le.AppendUint32(b, 1)
	b = le.AppendUint32(b, end)
	b = le.AppendUint32(b, 0)
	b = le.AppendUint32(b, 0)
	for range 108 {
		b = le.AppendUint32(b, free)
	}
	sectorOf := func(words []uint32) []byte {
		var s []byte
		for i := range sector / 4 {
			w := uint32(free)
			if i < len(words) {
				w = words[i]
			}
			s = le.AppendUint32(s, w)
		}
		return s
	}
	b = append(b, sectorOf(fat)...)
	var dir []byte
	for _, e := range entries {
		name := make([]byte, 64)
		u := utf16le(e.name)
		copy(name, u)
		dir = append(dir, name...)
		dir = le.AppendUint16(dir, uint16(len(u)+2))
		dir = append(dir, e.kind, 1)
		dir = le.AppendUint32(dir, e.left)
		dir = le.AppendUint32(dir, e.right)
		dir = le.AppendUint32(dir, e.child)
		dir = append(dir, make([]byte, 16+4+8+8)...)
		dir = le.AppendUint32(dir, e.start)
		dir = le.AppendUint64(dir, uint64(e.size))
	}
	for len(dir) < dirSectors*sector {
		unused := make([]byte, 128)
		le.PutUint32(unused[68:], none)
		le.PutUint32(unused[72:], none)
		le.PutUint32(unused[76:], none)
		dir = append(dir, unused...)
	}
	b = append(b, dir...)
	b = append(b, sectorOf(minifat)...)
	b = append(b, ministream...)
	return append(b, make([]byte, miniSectors*sector-len(ministream))...)
}
