package ops

import (
	"os"
	"regexp"
	"slices"
	"strings"
	"testing"
)

func extensibleEnum(t *testing.T, schema string) []string {
	t.Helper()
	b, err := os.ReadFile("../contract/openapi.yaml")
	if err != nil {
		t.Fatal(err)
	}
	s := string(b)
	i := strings.Index(s, "\n    "+schema+":\n")
	if i < 0 {
		t.Fatalf("contract has no schema %s", schema)
	}
	m := regexp.MustCompile(`x-extensible-enum: \[([^\]]*)\]`).FindStringSubmatch(s[i:])
	if m == nil {
		t.Fatalf("schema %s has no x-extensible-enum", schema)
	}
	var out []string
	for _, v := range strings.Split(m[1], ",") {
		out = append(out, strings.TrimSpace(v))
	}
	return out
}

func names[T ~string](values []T) []string {
	out := make([]string, len(values))
	for i, v := range values {
		out[i] = string(v)
	}
	return out
}

func TestEnumsMatchContract(t *testing.T) {
	for schema, got := range map[string][]string{
		"FileProblem":  names(Problems),
		"RevisionKind": names(RevisionKinds),
		"RemovedKind":  names(RemovedKinds),
	} {
		if want := extensibleEnum(t, schema); !slices.Equal(got, want) {
			t.Errorf("%s: ops lists %v, contract lists %v", schema, got, want)
		}
	}
}
