"""python-docx 1.2.0 on tests/cases/read-docx.json, through its public API (Document, paragraphs, tables, sections,
comments) mapped to the contract's DocxResult. What the API does not give (outline levels, list levels, pictures,
footnotes, endnotes, revisions, package problems other than "not a package" and "not Word") stays out, so those
cases fail for it."""
import io
import os
import sys
import zipfile

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import harness  # noqa: E402

docx = None


def setup():
    global docx
    import docx as d
    docx = d


def para(p):
    b = {"type": "paragraph", "text": p.text}
    sid = p.style.style_id if p.style is not None else None
    if sid:
        b["style"] = sid
    name = (p.style.name or "") if p.style is not None else ""
    if name.lower().startswith("heading "):
        n = name[8:]
        if n.isdigit() and 1 <= int(n) <= 9:
            b["heading"] = int(n)
    return b


def blocks(container):
    out = []
    for item in container.iter_inner_content():
        if isinstance(item, docx.table.Table):
            rows, above = [], []
            for r in item.rows:
                cells, seen, grid = [], set(), [c._tc for c in r.cells]
                for i, c in enumerate(r.cells):
                    if id(c._tc) in seen:
                        continue
                    seen.add(id(c._tc))
                    if i < len(above) and above[i] is c._tc:
                        cells.append({"blocks": [], "col_span": c.grid_span, "merged": True})
                    else:
                        cells.append({"blocks": blocks(c), "col_span": c.grid_span})
                above = grid
                rows.append({"cells": cells})
            out.append({"type": "table", "rows": rows})
        else:
            out.append(para(item))
    return out


def story(part_of, parts):
    out = []
    for s in parts:
        if s.is_linked_to_previous:
            continue
        name = str(s.part.partname)
        if name not in {o["part"] for o in out}:
            out.append({"part": name, "blocks": blocks(s)})
    return out


def read(data):
    try:
        d = docx.Document(io.BytesIO(data))
    except zipfile.BadZipFile:
        return harness.invalid("not_package")
    except ValueError as e:
        if "not a Word file" in str(e):
            return harness.invalid("kind")
        return harness.invalid("malformed")
    except Exception:  # noqa: BLE001
        return harness.invalid("malformed")
    comments = []
    for c in d.comments:
        e = {"id": str(c.comment_id), "author": c.author, "text": "\n".join(p.text for p in c.paragraphs)}
        if c.initials:
            e["initials"] = c.initials
        if c.timestamp:
            e["date"] = c.timestamp.strftime("%Y-%m-%dT%H:%M:%SZ")
        comments.append(e)
    return {"valid": True, "problems": [], "body": blocks(d), "headers": story(d, [s.header for s in d.sections]),
            "footers": story(d, [s.footer for s in d.sections]), "footnotes": [], "endnotes": [], "comments": comments,
            "revisions": [], "images": []}


def run(case):
    try:
        data = harness.data(case)
    except ValueError:
        return harness.invalid("not_package")
    return read(data)


if __name__ == "__main__":
    harness.main("read-docx.json", run, setup)
