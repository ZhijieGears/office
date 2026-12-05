"""docx-revisions 0.1.5 on tests/cases/accept-revisions.json: RevisionDocument.accept_all, the count being the
tracked changes its paragraphs list before accepting; the written file is read back with python_docx.py, the
python-docx 1.2.0 mapping, only to check (harness.main, outside the timed calls)."""
import io
import os
import sys
import zipfile

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import harness  # noqa: E402
import python_docx  # noqa: E402

RevisionDocument = None


def setup():
    global RevisionDocument
    python_docx.setup()
    from docx_revisions import RevisionDocument as r
    RevisionDocument = r


def run(case):
    try:
        data = harness.data(case)
    except ValueError:
        return harness.invalid("not_package")
    try:
        doc = RevisionDocument(io.BytesIO(data))
    except zipfile.BadZipFile:
        return harness.invalid("not_package")
    except ValueError as e:
        return harness.invalid("kind" if "not a Word file" in str(e) else "malformed")
    except Exception:  # noqa: BLE001
        return harness.invalid("malformed")
    accepted = sum(len(p.track_changes) for p in doc.all_paragraphs)
    doc.accept_all()
    out = io.BytesIO()
    doc.save(out)
    return {"valid": True, "problems": [], "accepted": accepted, "file": out.getvalue()}


if __name__ == "__main__":
    harness.main("accept-revisions.json", run, setup, python_docx.read)
