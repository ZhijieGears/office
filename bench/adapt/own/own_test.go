package own

import (
	"reflect"
	"testing"

	"github.com/ZhijieGears/office/bench/cases"
	"github.com/ZhijieGears/office/gen"
)

func TestRunDoesOnlyTheGearsWork(t *testing.T) {
	src, err := cases.Of("xlsx 读取")
	if err != nil {
		t.Fatal(err)
	}
	all, _, err := src.Read("xlsx 读取", "../../..")
	if err != nil {
		t.Fatal(err)
	}
	c := all[0]
	in := PrepareReadXlsx(c)
	want := ReadXlsx(in)
	saved := c["input"]
	c["input"] = "not base64!"
	got := ReadXlsx(in)
	c["input"] = saved
	if !reflect.DeepEqual(got, want) {
		t.Error("Run reads the case again after Prepare")
	}
	// The race runtime drops sync.Pool Puts at random (Put in https://go.dev/src/sync/pool.go), so the flate writers
	// archive/zip pools are allocated again a varying number of times and the counts cannot be compared.
	if raceEnabled {
		return
	}
	req := as[*gen.ReadXlsxRequest](in)
	timed := testing.AllocsPerRun(20, func() { ReadXlsx(in) })
	gearOnly := testing.AllocsPerRun(20, func() { _, _ = gear().ReadXlsx(ctx, req) })
	if timed != gearOnly {
		t.Errorf("a timed call allocates %v times, the Gear's method %v", timed, gearOnly)
	}
}
