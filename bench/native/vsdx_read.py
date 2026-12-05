"""vsdx 0.6.1 (dave-howard/vsdx) on tests/cases/read-vsdx.json, through its public API (VisioFile, pages,
child_shapes, sub_shapes, text, data_properties, master_page, connects) mapped to the contract's VsdxResult.
VisioFile opens a file by name only, so each case is written to a temporary .vsdx file first. The API does not
tell background pages, so every page is reported as a foreground one."""
import os
import sys
import tempfile
import zipfile

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import harness  # noqa: E402

vsdx = None
TMP = os.path.join(tempfile.gettempdir(), "office-bench-vsdx.vsdx")


def setup():
    global vsdx
    import vsdx as v
    vsdx = v


def shapes_of(shapes, parent, out):
    for s in shapes:
        e = {"id": str(s.ID)}
        if parent:
            e["parent"] = parent
        e["name"] = s.xml.attrib.get("NameU") or s.xml.attrib.get("Name") or s.universal_name or ""
        mp = s.master_page
        if mp is not None:
            e["master"] = mp.name
        e["text"] = (s.text or "").rstrip("\n")
        data = [{"name": k, "label": d.label if hasattr(d, "label") else k, "value": str(d.value or "")}
                for k, d in (s.data_properties or {}).items()]
        if data:
            e["data"] = data
        out.append(e)
        shapes_of(s.sub_shapes(), str(s.ID), out)


def run(case):
    try:
        data = harness.data(case)
    except ValueError:
        return harness.invalid("not_package")
    with open(TMP, "wb") as f:
        f.write(data)
    try:
        with vsdx.VisioFile(TMP) as vis:
            res = {"valid": True, "problems": [], "pages": []}
            for p in vis.pages:
                shapes = []
                shapes_of(p.child_shapes, "", shapes)
                page = {"name": p.name, "background": False, "shapes": shapes,
                        "connects": [{"from": str(c.connector_shape_id), "to": str(c.shape_id)} for c in p.connects]}
                res["pages"].append(page)
            return res
    except zipfile.BadZipFile:
        return harness.invalid("not_package")
    except Exception:  # noqa: BLE001
        return harness.invalid("malformed")


if __name__ == "__main__":
    harness.main("read-vsdx.json", run, setup)
