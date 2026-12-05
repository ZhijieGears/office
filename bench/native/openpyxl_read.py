"""openpyxl 3.1.5 on tests/cases/read-xlsx.json, through its public API (load_workbook twice, for formulas and for
cached values; sheet_state, merged_cells, column_dimensions, row_dimensions, defined_names, epoch) mapped to the
contract's XlsxResult. Numbers come back as Python floats, so text the file stores in another form (1E-2) differs;
cell styles are not mapped."""
import datetime
import io
import os
import sys
import zipfile

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import harness  # noqa: E402

openpyxl = None


def setup():
    global openpyxl
    import openpyxl as o
    openpyxl = o


def num(v):
    if isinstance(v, bool):
        return "1" if v else "0"
    if isinstance(v, float) and v.is_integer():
        return str(int(v))
    return repr(v) if isinstance(v, float) else str(v)


def cell_of(c, cv, formulas, date1904):
    from openpyxl.utils.datetime import to_excel
    out = {"ref": c.coordinate}
    v = cv.value
    if isinstance(v, (datetime.datetime, datetime.date, datetime.time)):
        epoch = openpyxl.utils.datetime.CALENDAR_MAC_1904 if date1904 else openpyxl.utils.datetime.CALENDAR_WINDOWS_1900
        out["type"], out["value"] = "number", num(to_excel(v, epoch))
        if isinstance(v, datetime.time) or (isinstance(v, datetime.datetime) and v.date() == datetime.date(1899, 12, 30) and not date1904):
            out["date"] = v.strftime("%H:%M:%S")
        elif isinstance(v, datetime.datetime) and v.time() == datetime.time(0):
            out["date"] = v.strftime("%Y-%m-%d")
        else:
            out["date"] = v.strftime("%Y-%m-%dT%H:%M:%S")
    elif v is None:
        out["type"] = "empty"
    elif cv.data_type == "b":
        out["type"], out["value"] = "boolean", num(v)
    elif cv.data_type == "e":
        out["type"], out["value"] = "error", str(v)
    elif isinstance(v, (int, float)):
        out["type"], out["value"] = "number", num(v)
    else:
        out["type"], out["value"] = "string", str(v)
    f = c.value
    if formulas and isinstance(f, str) and f.startswith("="):
        out["formula"] = f[1:]
    elif formulas and hasattr(f, "text"):
        out["formula"] = f.text[1:] if f.text.startswith("=") else f.text
    if out["type"] == "empty" and "formula" not in out:
        return None
    return out


def read_sheet(ws, wv, first, count, formulas, date1904):
    sh = {"name": ws.title, "state": {"veryHidden": "very_hidden"}.get(ws.sheet_state, ws.sheet_state),
          "kind": "chartsheet" if not hasattr(ws, "iter_rows") else "worksheet", "merged": [], "rows": [], "more": False}
    if sh["kind"] == "chartsheet":
        return sh
    if ws.max_row > 1 or ws.max_column > 1 or ws["A1"].value is not None:
        sh["dimension"] = ws.dimensions
    sh["merged"] = [str(r) for r in ws.merged_cells.ranges]
    hidden = [f"{d.min and openpyxl.utils.get_column_letter(d.min)}:{openpyxl.utils.get_column_letter(d.max)}"
              for d in ws.column_dimensions.values() if d.hidden]
    if hidden:
        sh["hidden_columns"] = hidden
    last = first + count - 1 if count else ws.max_row
    for r in range(first, min(last, ws.max_row) + 1):
        row = {"row": r, "cells": []}
        if ws.row_dimensions[r].hidden:
            row["hidden"] = True
        for c in ws[r]:
            got = cell_of(c, wv[c.coordinate], formulas, date1904)
            if got:
                row["cells"].append(got)
        if row["cells"] or row.get("hidden"):
            sh["rows"].append(row)
    sh["more"] = bool(count) and ws.max_row > last
    return sh


def run(case):
    try:
        data = harness.data(case)
    except ValueError:
        return harness.invalid("not_package")
    try:
        wf = openpyxl.load_workbook(io.BytesIO(data), data_only=False)
        wv = openpyxl.load_workbook(io.BytesIO(data), data_only=True)
    except zipfile.BadZipFile:
        return harness.invalid("not_package")
    except Exception:  # noqa: BLE001
        return harness.invalid("malformed")
    p = case.get("params") or {}
    w = p.get("rows") or {}
    date1904 = wf.epoch == openpyxl.utils.datetime.CALENDAR_MAC_1904
    res = {"valid": True, "problems": [], "date1904": date1904, "sheets": [], "defined_names": []}
    for ws in wf.worksheets + wf.chartsheets:
        if p.get("sheets") and ws.title not in p["sheets"]:
            continue
        res["sheets"].append(read_sheet(ws, wv[ws.title], w.get("first", 1), w.get("count", 0), p.get("formulas", True), date1904))
    order = {n: i for i, n in enumerate(wf.sheetnames)}
    res["sheets"].sort(key=lambda s: order[s["name"]])
    for name, d in wf.defined_names.items():
        res["defined_names"].append({"name": name, "value": d.attr_text})
    for ws in wf.worksheets:
        for name, d in ws.defined_names.items():
            e = {"name": name, "sheet": ws.title, "value": d.attr_text}
            if d.hidden:
                e["hidden"] = True
            res["defined_names"].append(e)
    return res


if __name__ == "__main__":
    harness.main("read-xlsx.json", run, setup)
