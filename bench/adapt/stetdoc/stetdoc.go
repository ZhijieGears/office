// Package stetdoc runs stetdoc.wasm, stetdoc-core 0.9.6 built for WebAssembly by wasm/build.sh, in wazero v1.12.0:
// the candidate stetdoc@wasm of the part 接受修订. Before the package goes to stetdoc, the adapter makes the two
// checks stetdoc 0.9.6 lacks (bench/stetdoc native readings, candidates.yaml): an OLE compound file holding an
// EncryptedPackage stream is an encrypted document ([MS-OFFCRYPTO] section 2.3.4.4), and the parts' declared sizes are held
// to the Gear's default limits in its order (gear.yaml, limits.unpacked_bytes and limits.ratio; ops/opc.go): more than
// 256 MiB in all is too large, a part past 1 MiB declaring more than 200 times its compressed size is refused.
package stetdoc

import (
	"archive/zip"
	"bytes"
	"context"
	_ "embed"
	"encoding/base64"
	"errors"
	"sync"
	"unicode/utf16"

	"github.com/tetratelabs/wazero"
	"github.com/tetratelabs/wazero/api"
	"github.com/tetratelabs/wazero/imports/wasi_snapshot_preview1"

	"github.com/ZhijieGears/office/gen"
)

//go:embed stetdoc.wasm
var wasm []byte

type module struct {
	sync.Mutex
	mod                                 api.Module
	alloc, free, accept, outPtr, outLen api.Function
	accepted                            api.Function
}

var instance = sync.OnceValues(func() (*module, error) {
	ctx := context.Background()
	rt := wazero.NewRuntime(ctx)
	if _, err := wasi_snapshot_preview1.Instantiate(ctx, rt); err != nil {
		return nil, err
	}
	compiled, err := rt.CompileModule(ctx, wasm)
	if err != nil {
		return nil, err
	}
	mod, err := rt.InstantiateModule(ctx, compiled, wazero.NewModuleConfig().WithStartFunctions("_initialize"))
	if err != nil {
		return nil, err
	}
	m := &module{
		mod: mod, alloc: mod.ExportedFunction("sd_alloc"), free: mod.ExportedFunction("sd_free"),
		accept: mod.ExportedFunction("sd_accept"), outPtr: mod.ExportedFunction("sd_out_ptr"),
		outLen: mod.ExportedFunction("sd_out_len"), accepted: mod.ExportedFunction("sd_accepted"),
	}
	if m.alloc == nil || m.free == nil || m.accept == nil || m.outPtr == nil || m.outLen == nil || m.accepted == nil {
		return nil, errors.New("stetdoc.wasm lacks an export")
	}
	return m, nil
})

var problems = []gen.FileProblem{"", "malformed", "too_large", "legacy", "not_package", "kind", "part_name", "dtd"}

func Prepare(c map[string]any) any {
	if _, err := instance(); err != nil {
		panic(err)
	}
	return c["input"]
}

func invalid(p gen.FileProblem) *gen.AcceptResult {
	return &gen.AcceptResult{Problems: []gen.FileProblem{p}}
}

func Accept(in any) any {
	s, _ := in.(string)
	data, err := base64.StdEncoding.DecodeString(s)
	if err != nil {
		return invalid("not_package")
	}
	if p := check(data); p != "" {
		return invalid(p)
	}
	m, err := instance()
	if err != nil {
		return invalid("malformed")
	}
	out, accepted, code, err := m.run(data)
	if err != nil || int(code) >= len(problems) {
		return invalid("malformed")
	}
	if code != 0 {
		return invalid(problems[code])
	}
	return &gen.AcceptResult{
		Valid: true, Problems: []gen.FileProblem{}, File: gen.NewOptString(base64.StdEncoding.EncodeToString(out)),
		Accepted: gen.NewOptInt(int(accepted)),
	}
}

var (
	cfbMagic        = []byte{0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1}
	encryptedStream = func() []byte {
		var b []byte
		for _, u := range utf16.Encode([]rune("EncryptedPackage")) {
			b = append(b, byte(u), byte(u>>8))
		}
		return b
	}()
)

const (
	unpacked   = 256 << 20
	ratioGrace = 1 << 20
	ratio      = 200
)

func check(data []byte) gen.FileProblem {
	if bytes.HasPrefix(data, cfbMagic) {
		if bytes.Contains(data, encryptedStream) {
			return "encrypted"
		}
		return ""
	}
	z, err := zip.NewReader(bytes.NewReader(data), int64(len(data)))
	if err != nil {
		return ""
	}
	var declared uint64
	for _, f := range z.File {
		declared += f.UncompressedSize64
		if declared > unpacked {
			return "too_large"
		}
		if f.UncompressedSize64 > ratioGrace && f.UncompressedSize64 > ratio*f.CompressedSize64 {
			return "ratio"
		}
	}
	return ""
}

func (m *module) run(data []byte) ([]byte, uint32, uint32, error) {
	m.Lock()
	defer m.Unlock()
	ctx := context.Background()
	n := uint64(len(data))
	res, err := m.alloc.Call(ctx, n)
	if err != nil {
		return nil, 0, 0, err
	}
	p := res[0]
	defer func() { _, _ = m.free.Call(ctx, p, n) }()
	if !m.mod.Memory().Write(uint32(p), data) {
		return nil, 0, 0, errors.New("stetdoc.wasm: write out of memory")
	}
	res, err = m.accept.Call(ctx, p, n)
	if err != nil {
		return nil, 0, 0, err
	}
	code := uint32(res[0])
	if code != 0 {
		return nil, 0, code, nil
	}
	ptr, err := m.outPtr.Call(ctx)
	if err != nil {
		return nil, 0, 0, err
	}
	size, err := m.outLen.Call(ctx)
	if err != nil {
		return nil, 0, 0, err
	}
	acc, err := m.accepted.Call(ctx)
	if err != nil {
		return nil, 0, 0, err
	}
	b, ok := m.mod.Memory().Read(uint32(ptr[0]), uint32(size[0]))
	if !ok {
		return nil, 0, 0, errors.New("stetdoc.wasm: output out of memory")
	}
	return bytes.Clone(b), uint32(acc[0]), 0, nil
}
