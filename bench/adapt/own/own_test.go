package own

import (
	"reflect"
	"testing"

	"github.com/ZhijieGears/office/bench/cases"
	"github.com/ZhijieGears/office/gen"
)

// The timed call does only the Gear's work on the request Prepare decoded: it does not read the case again, and it
// allocates what the Gear's own method allocates on that request.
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
	req := in.(*gen.ReadXlsxRequest)
	timed := testing.AllocsPerRun(20, func() { ReadXlsx(in) })
	gearOnly := testing.AllocsPerRun(20, func() { _, _ = gear().ReadXlsx(ctx, req) })
	if timed != gearOnly {
		t.Errorf("a timed call allocates %v times, the Gear's method %v", timed, gearOnly)
	}
}
