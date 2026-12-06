"""Native benchmark loop for devkit v0.12.0 gearbench (bench/native.yaml): prints "value <ns> <cpu-ns> <B>" per
sample, "mem <bytes>" when GEARBENCH_MEM=1 and "cases <passed>/<total>"; time and allocations are over the cases passed
(all cases when none pass). Allocations come from tracemalloc. A write part's run returns the written package's bytes
under "file"; main reads them back with the given reader only to check, outside the timed calls."""
import base64
import gc
import io
import json
import os
import sys
import time
import tracemalloc
import zipfile

INPUTS = ("input", "request", "params", "note", "source")


def load(name):
    with open(os.path.join("..", "tests", "cases", name), encoding="utf-8") as f:
        return json.load(f)["cases"]


def data(case):
    return base64.b64decode(case["input"], validate=True)


def invalid(problem):
    return {"valid": False, "problems": [problem]}


def want(case):
    return {k: v for k, v in case.items() if k not in INPUTS}


def described(result, read):
    """A written package as the cases hold it: sorted part names and what the candidate's own reader gives."""
    if read is None or not isinstance(result, dict) or not isinstance(result.get("file"), bytes):
        return result
    out = result["file"]
    names = sorted("/" + n for n in zipfile.ZipFile(io.BytesIO(out)).namelist())
    return {**result, "file": {"parts": names, "read": read(out)}}


def safe(run, case):
    try:
        return run(case)
    except Exception:  # noqa: BLE001
        return None


def main(name, run, setup=lambda: None, read=None):
    mem = os.environ.get("GEARBENCH_MEM") == "1"
    if mem:
        tracemalloc.start()
        before = tracemalloc.get_traced_memory()[0]
    setup()
    cases = load(name)
    if mem:
        for _ in range(100):
            for c in cases:
                safe(run, c)
        del cases
        gc.collect()
        print(f"mem {tracemalloc.get_traced_memory()[0] - before}")
        tracemalloc.stop()
        cases = load(name)
    passed = [i for i, c in enumerate(cases) if safe(lambda c: described(run(c), read), c) == want(c)]
    passing = [cases[i] for i in passed]
    print(f"cases {len(passing)}/{len(cases)}")
    print("passed " + ",".join(map(str, passed)), file=sys.stderr)
    # Timed over the cases the candidate passes, as gearbench's same-case readings are (devkit v0.12.2 README).
    cases = passing or cases
    tracemalloc.start()
    allocated = 0
    for c in cases:
        start = tracemalloc.get_traced_memory()[0]
        tracemalloc.reset_peak()
        safe(run, c)
        allocated += tracemalloc.get_traced_memory()[1] - start
    tracemalloc.stop()
    count = int(os.environ.get("GEARBENCH_COUNT", "5"))
    for _ in range(count):
        n, wall0, cpu0 = 0, time.perf_counter_ns(), time.process_time_ns()
        while time.perf_counter_ns() - wall0 < 1_000_000_000:
            for c in cases:
                safe(run, c)
            n += len(cases)
        wall, cpu = time.perf_counter_ns() - wall0, time.process_time_ns() - cpu0
        print(f"value {wall / n:.0f} {cpu / n:.0f} {allocated / len(cases):.0f}")
