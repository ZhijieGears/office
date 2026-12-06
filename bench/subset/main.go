// Command subset times this Gear's own implementation of a part on the cases a native candidate passes, the
// indexes its bench prints to stderr ("passed 3,7"), so the native readings, which gearbench takes over those cases
// only (devkit v0.12.2 README, same-case readings), have a reading of ours to compare with. It prints the native
// protocol's lines: "value <ns> <cpu-ns> <B>" per sample of 1 s, GEARBENCH_COUNT samples (5 when unset).
//
// Usage, from bench/: go run ./subset <part> <indexes>
package main

import (
	"fmt"
	"os"
	"runtime"
	"strconv"
	"strings"
	"syscall"
	"time"

	"github.com/ZhijieGears/office/bench/compare"
)

func main() {
	if len(os.Args) != 3 {
		fmt.Fprintln(os.Stderr, "usage: subset <part> <indexes>")
		os.Exit(2)
	}
	parts, err := compare.Find(os.Args[1:2])
	if err != nil {
		fail(err)
	}
	p := parts[0]
	all, echo, err := p.Cases("..")
	if err != nil {
		fail(err)
	}
	own := p.Candidates[p.OwnIndex()]
	var cases []any
	for _, s := range strings.Split(os.Args[2], ",") {
		i, err := strconv.Atoi(s)
		if err != nil || i < 0 || i >= len(all) {
			fail(fmt.Errorf("bad index %q", s))
		}
		in := own.Input(all[i])
		if !p.Passes(own, in, all[i], echo) {
			fail(fmt.Errorf("own fails case %q", all[i]["note"]))
		}
		cases = append(cases, in)
	}
	var m runtime.MemStats
	runtime.ReadMemStats(&m)
	a0 := m.TotalAlloc
	const passes = 20
	for range passes {
		for _, c := range cases {
			own.Run(c)
		}
	}
	runtime.ReadMemStats(&m)
	per := float64(m.TotalAlloc-a0) / float64(passes*len(cases))
	count := 5
	if n, err := strconv.Atoi(os.Getenv("GEARBENCH_COUNT")); err == nil && n > 0 {
		count = n
	}
	for range count {
		w0, c0 := time.Now(), cpu()
		n := 0
		for time.Since(w0) < time.Second {
			for _, c := range cases {
				own.Run(c)
			}
			n += len(cases)
		}
		wall, used := time.Since(w0), cpu()-c0
		fmt.Printf("value %.0f %.0f %.0f\n", float64(wall.Nanoseconds())/float64(n), float64(used.Nanoseconds())/float64(n), per)
	}
}

func cpu() time.Duration {
	var u syscall.Rusage
	if err := syscall.Getrusage(syscall.RUSAGE_SELF, &u); err != nil {
		fail(err)
	}
	return time.Duration(u.Utime.Nano() + u.Stime.Nano())
}

func fail(err error) {
	fmt.Fprintln(os.Stderr, err)
	os.Exit(1)
}
