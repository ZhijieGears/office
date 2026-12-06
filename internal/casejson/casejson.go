package casejson

import (
	"bytes"
	"encoding/json"
	"maps"
	"math/big"
	"reflect"
	"slices"
	"strings"
)

// NotCompared are the case fields that describe a case, not its result: the request, the batch parameters, the
// note and where the expected values come from (launchpad docs/platform/gears.md section 2.4).
var NotCompared = []string{"request", "params", "note", "source"}

func Expected(c map[string]any, inputs, echo []string) map[string]any {
	r := map[string]any{}
	for k, v := range c {
		if !slices.Contains(NotCompared, k) && !slices.Contains(echo, k) &&
			!slices.ContainsFunc(inputs, func(in string) bool { return strings.Split(in, ":")[0] == k }) {
			r[k] = v
		}
	}
	return r
}

func Matches(got any, c map[string]any, inputs, echo []string) bool {
	g, err := asJSON(got)
	if err != nil {
		return false
	}
	if m, ok := g.(map[string]any); ok {
		m = maps.Clone(m)
		for _, k := range echo {
			delete(m, k)
		}
		g = m
	}
	w, err := asJSON(Expected(c, inputs, echo))
	if err != nil {
		return false
	}
	return Same(g, w)
}

func Decode(b []byte, v any) error {
	d := json.NewDecoder(bytes.NewReader(b))
	d.UseNumber()
	return d.Decode(v)
}

func Same(a, b any) bool {
	switch x := a.(type) {
	case json.Number:
		y, ok := b.(json.Number)
		if !ok {
			return false
		}
		rx, okx := new(big.Rat).SetString(string(x))
		ry, oky := new(big.Rat).SetString(string(y))
		return okx && oky && rx.Cmp(ry) == 0
	case map[string]any:
		y, ok := b.(map[string]any)
		if !ok || len(x) != len(y) {
			return false
		}
		for k, v := range x {
			if w, ok := y[k]; !ok || !Same(v, w) {
				return false
			}
		}
		return true
	case []any:
		y, ok := b.([]any)
		if !ok || len(x) != len(y) {
			return false
		}
		for i := range x {
			if !Same(x[i], y[i]) {
				return false
			}
		}
		return true
	}
	return reflect.DeepEqual(a, b)
}

func asJSON(v any) (any, error) {
	b, err := json.Marshal(v)
	if err != nil {
		return nil, err
	}
	var out any
	return out, Decode(b, &out)
}
