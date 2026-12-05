"""python-pptx 1.0.2 on tests/cases/read-pptx.json, through its public API (Presentation, slides, shapes, text
frames, tables, pictures, notes_slide) mapped to the contract's PptxResult. The hidden flag, a picture's part
and its alternative text read the elements, which the API does not expose (ECMA-376 Part 1, 19.3.1.38 sld,
19.3.1.12 cNvPr)."""
import hashlib
import base64
import io
import os
import sys
import zipfile

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import harness  # noqa: E402

pptx = None
PH = {1: "title", 3: "ctrTitle", 4: "subTitle", 2: "body", 7: "obj"}


def setup():
    global pptx
    import pptx as p
    import pptx.shapes.graphfrm  # noqa: F401
    import pptx.shapes.group  # noqa: F401
    import pptx.shapes.picture  # noqa: F401
    pptx = p


def paragraphs(tf):
    return [{"text": "".join(r.text for r in p.runs) if not p.text else p.text.replace("\x0b", "\n"), "level": p.level}
            for p in tf.paragraphs if p.text or p.runs]


def shapes_of(shapes, images, want_data):
    out = []
    for s in shapes:
        if isinstance(s, pptx.shapes.group.GroupShape):
            out.extend(shapes_of(s.shapes, images, want_data))
            continue
        e = {"name": s.name}
        if s.is_placeholder:
            e["placeholder"] = PH.get(int(s.placeholder_format.type), str(s.placeholder_format.type).lower())
        if isinstance(s, pptx.shapes.picture.Picture):
            img = s.image
            part = str(s.part.related_part(s._element.blip_rId).partname)
            e["image"] = {"part": part, "name": s.name}
            if s._element.nvPicPr.cNvPr.get("descr"):
                e["image"]["description"] = s._element.nvPicPr.cNvPr.get("descr")
            if part not in {i["part"] for i in images}:
                d = {"part": part, "content_type": img.content_type, "size": len(img.blob), "sha256": hashlib.sha256(img.blob).hexdigest()}
                if want_data:
                    d["data"] = base64.b64encode(img.blob).decode()
                images.append(d)
        elif isinstance(s, pptx.shapes.graphfrm.GraphicFrame) and s.has_table:
            e["table"] = [[c.text.replace("\x0b", "\n") for c in r.cells] for r in s.table.rows]
        elif s.has_text_frame:
            ps = paragraphs(s.text_frame)
            if ps:
                e["paragraphs"] = ps
        out.append(e)
    return out


def run(case):
    try:
        data = harness.data(case)
    except ValueError:
        return harness.invalid("not_package")
    try:
        prs = pptx.Presentation(io.BytesIO(data))
    except zipfile.BadZipFile:
        return harness.invalid("not_package")
    except ValueError as e:
        return harness.invalid("kind" if "not a PowerPoint file" in str(e) else "malformed")
    except Exception:  # noqa: BLE001
        return harness.invalid("malformed")
    want_data = (case.get("params") or {}).get("images", False)
    res = {"valid": True, "problems": [], "slides": [], "images": []}
    for n, sl in enumerate(prs.slides, 1):
        e = {"number": n, "hidden": sl._element.get("show") == "0", "layout": sl.slide_layout.name}
        if sl.shapes.title is not None and sl.shapes.title.has_text_frame:
            e["title"] = sl.shapes.title.text_frame.text.replace("\x0b", "\n")
        e["shapes"] = shapes_of(sl.shapes, res["images"], want_data)
        e["notes"] = [p.text for p in sl.notes_slide.notes_text_frame.paragraphs if p.text] if sl.has_notes_slide and sl.notes_slide.notes_text_frame else []
        res["slides"].append(e)
    return res


if __name__ == "__main__":
    harness.main("read-pptx.json", run, setup)
