"""docxcompose 2.2.0 on tests/cases/compose-docx.json: Composer.append for parts after the base (a page break or a
new section added with python-docx 1.2.0 before each, as the request asks) and Composer.insert at the marker
paragraph, which is then removed. The written file is read back with python_docx.py, the python-docx mapping, only to check
(harness.main, outside the timed calls)."""
import base64
import io
import os
import sys
import zipfile

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import harness  # noqa: E402
import python_docx  # noqa: E402

Composer = None


def setup():
    global Composer
    python_docx.setup()
    from docxcompose.composer import Composer as c
    Composer = c


def open_doc(b64, index, problems):
    try:
        data = base64.b64decode(b64, validate=True)
        return python_docx.docx.Document(io.BytesIO(data))
    except zipfile.BadZipFile:
        problems.append({"file": index, "problem": "not_package"})
    except ValueError as e:
        problems.append({"file": index, "problem": "kind" if "not a Word file" in str(e) else "not_package"})
    except Exception:  # noqa: BLE001
        problems.append({"file": index, "problem": "malformed"})
    return None


def run(case):
    req = case["request"]
    problems = []
    base = open_doc(req["base"], 0, problems)
    if base is None:
        return {"valid": False, "problems": problems}
    composer = Composer(base)
    for i, part in enumerate(req["parts"], 1):
        doc = open_doc(part["file"], i, problems)
        if doc is None:
            return {"valid": False, "problems": problems}
        if part.get("marker"):
            at = next((k for k, p in enumerate(base.element.body) if p.tag.endswith("}p") and "".join(p.itertext()) == part["marker"]), None)
            if at is None:
                return {"valid": False, "problems": [{"file": i, "problem": "marker"}]}
            marker = base.element.body[at]
            composer.insert(at, doc)
            marker.getparent().remove(marker)
            continue
        brk = part.get("break", "page")
        if brk == "page":
            base.add_page_break()
        elif brk == "section":
            base.add_section()
        composer.append(doc)
    out = io.BytesIO()
    composer.save(out)
    return {"valid": True, "problems": [], "file": out.getvalue()}


if __name__ == "__main__":
    harness.main("compose-docx.json", run, setup, python_docx.read)
