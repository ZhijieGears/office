"""Builders of small Office Open XML packages and of the results expected from them, for tests/make/make.py and
tests/make/cases_write.py: each part written as XML text, packed by
the zipfile module with fixed entry dates so the same script gives the same bytes."""
import base64
import hashlib
import struct
import zipfile
import zlib
from io import BytesIO

W = "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
R = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
A = "http://schemas.openxmlformats.org/drawingml/2006/main"
P = "http://schemas.openxmlformats.org/presentationml/2006/main"
S = "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
WP = "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"
PIC = "http://schemas.openxmlformats.org/drawingml/2006/picture"
MC = "http://schemas.openxmlformats.org/markup-compatibility/2006"
WPS = "http://schemas.microsoft.com/office/word/2010/wordprocessingShape"
V = "urn:schemas-microsoft-com:vml"
O = "urn:schemas-microsoft-com:office:office"
VISIO = "http://schemas.microsoft.com/office/visio/2012/main"
RT = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/"
PKG_RT = "http://schemas.openxmlformats.org/package/2006/relationships/metadata/"
MSRT = "http://schemas.microsoft.com/office/2006/relationships/"
VISIO_RT = "http://schemas.microsoft.com/visio/2010/relationships/"
OX = "application/vnd.openxmlformats-officedocument."
DECL = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>\n'
DATE = (1980, 1, 1, 0, 0, 0)

WORD_NS = (f'xmlns:w="{W}" xmlns:r="{R}" xmlns:wp="{WP}" xmlns:a="{A}" xmlns:pic="{PIC}" xmlns:mc="{MC}" '
           f'xmlns:wps="{WPS}" xmlns:v="{V}" xmlns:o="{O}"')


def png(r, g, b):
    """A 1x1 RGB PNG of one colour."""
    def chunk(t, d):
        c = t + d
        return struct.pack(">I", len(d)) + c + struct.pack(">I", zlib.crc32(c) & 0xFFFFFFFF)
    raw = zlib.compress(b"\x00" + bytes([r, g, b]), 9)
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 1, 1, 8, 2, 0, 0, 0)) +
            chunk(b"IDAT", raw) + chunk(b"IEND", b""))


def sha(b):
    return hashlib.sha256(b).hexdigest()


def b64(b):
    return base64.b64encode(b).decode()


def rels(items):
    out = [DECL, '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">']
    for rid, typ, target, *ext in items:
        mode = ' TargetMode="External"' if ext and ext[0] else ""
        out.append(f'<Relationship Id="{rid}" Type="{typ}" Target="{target}"{mode}/>')
    out.append("</Relationships>")
    return "".join(out)


def pack(parts, overrides, defaults=None, order=None):
    """parts: name -> str or bytes (names without the leading /); overrides: name -> content type."""
    d = {"rels": "application/vnd.openxmlformats-package.relationships+xml", "xml": "application/xml",
         "png": "image/png", "bin": "application/vnd.openxmlformats-officedocument.oleObject"}
    d.update(defaults or {})
    ct = [DECL, '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">']
    for ext, t in d.items():
        ct.append(f'<Default Extension="{ext}" ContentType="{t}"/>')
    for name, t in overrides.items():
        ct.append(f'<Override PartName="/{name}" ContentType="{t}"/>')
    ct.append("</Types>")
    buf = BytesIO()
    with zipfile.ZipFile(buf, "w", zipfile.ZIP_DEFLATED) as z:
        z.writestr(zipfile.ZipInfo("[Content_Types].xml", DATE), "".join(ct), zipfile.ZIP_DEFLATED)
        for name in order or parts:
            data = parts[name]
            z.writestr(zipfile.ZipInfo(name, DATE), data if isinstance(data, bytes) else data.encode(), zipfile.ZIP_DEFLATED)
    return buf.getvalue()


def raw_zip(entries):
    """A ZIP of (name, bytes) as given, for packages that break the rules."""
    buf = BytesIO()
    with zipfile.ZipFile(buf, "w", zipfile.ZIP_DEFLATED) as z:
        for name, data in entries:
            z.writestr(zipfile.ZipInfo(name, DATE), data, zipfile.ZIP_DEFLATED)
    return buf.getvalue()


STYLES = (DECL + f'<w:styles {WORD_NS}>'
          '<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>'
          '<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/>'
          '<w:next w:val="Normal"/></w:style>'
          '<w:style w:type="paragraph" w:styleId="Heading2"><w:name w:val="heading 2"/><w:basedOn w:val="Normal"/>'
          '<w:pPr><w:outlineLvl w:val="1"/></w:pPr></w:style>'
          '<w:style w:type="paragraph" w:styleId="Title"><w:name w:val="Title"/><w:basedOn w:val="Normal"/></w:style>'
          '<w:style w:type="paragraph" w:styleId="ListBullet"><w:name w:val="List Bullet"/><w:basedOn w:val="Normal"/>'
          '<w:pPr><w:numPr><w:numId w:val="1"/></w:numPr></w:pPr></w:style>'
          '<w:style w:type="character" w:styleId="Secret"><w:name w:val="Secret"/><w:rPr><w:vanish/></w:rPr></w:style>'
          '</w:styles>')

NUMBERING = (DECL + f'<w:numbering {WORD_NS}>'
             '<w:abstractNum w:abstractNumId="0"><w:nsid w:val="11111111"/><w:lvl w:ilvl="0"><w:start w:val="1"/>'
             '<w:numFmt w:val="bullet"/><w:lvlText w:val="•"/></w:lvl><w:lvl w:ilvl="1"><w:start w:val="1"/>'
             '<w:numFmt w:val="bullet"/><w:lvlText w:val="o"/></w:lvl></w:abstractNum>'
             '<w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num></w:numbering>')

DOC_CT = OX + "wordprocessingml.document.main+xml"


def docx(body, *, styles=STYLES, numbering=None, comments=None, footnotes=None, endnotes=None, headers=(),
         footers=(), media=(), doc_rels=(), settings=None, core=None, app=None, custom=None, main_ct=DOC_CT,
         extra=(), root_rels=(), strict=False, sect=True):
    """body: the XML inside w:body. headers/footers: (name, xml) pairs; media: (name, bytes) under word/media."""
    ns = WORD_NS
    if strict:
        ns = ns.replace("schemas.openxmlformats.org/wordprocessingml/2006/main", "purl.oclc.org/ooxml/wordprocessingml/main")
        ns = ns.replace("schemas.openxmlformats.org/officeDocument/2006/relationships", "purl.oclc.org/ooxml/officeDocument/relationships")
    sectpr = "<w:sectPr>" + "".join(f'<w:headerReference w:type="default" r:id="h{i}"/>' for i in range(len(headers))) + \
        "".join(f'<w:footerReference w:type="default" r:id="f{i}"/>' for i in range(len(footers))) + \
        '<w:pgSz w:w="11906" w:h="16838"/></w:sectPr>' if sect else ""
    parts = {"word/document.xml": DECL + f'<w:document {ns} mc:Ignorable="wps"><w:body>{body}{sectpr}</w:body></w:document>'}
    over = {"word/document.xml": main_ct}
    drels = []
    rt = RT if not strict else "http://purl.oclc.org/ooxml/officeDocument/relationships/"
    if styles:
        parts["word/styles.xml"] = styles
        over["word/styles.xml"] = OX + "wordprocessingml.styles+xml"
        drels.append(("rStyles", rt + "styles", "styles.xml"))
    for name, xml, kind in ((("numbering.xml", numbering, "numbering"), ("comments.xml", comments, "comments"),
                            ("footnotes.xml", footnotes, "footnotes"), ("endnotes.xml", endnotes, "endnotes"),
                            ("settings.xml", settings, "settings"))):
        if xml:
            parts["word/" + name] = xml
            over["word/" + name] = OX + f"wordprocessingml.{kind}+xml"
            drels.append(("r" + kind, rt + kind, name))
    for i, (name, xml) in enumerate(headers):
        parts["word/" + name] = xml
        over["word/" + name] = OX + "wordprocessingml.header+xml"
        drels.append((f"h{i}", rt + "header", name))
    for i, (name, xml) in enumerate(footers):
        parts["word/" + name] = xml
        over["word/" + name] = OX + "wordprocessingml.footer+xml"
        drels.append((f"f{i}", rt + "footer", name))
    for name, data in media:
        parts["word/media/" + name] = data
    drels.extend(doc_rels)
    parts["word/_rels/document.xml.rels"] = rels(drels)
    roots = [("rId1", rt + "officeDocument", "word/document.xml")]
    if core is not None:
        parts["docProps/core.xml"] = core
        over["docProps/core.xml"] = "application/vnd.openxmlformats-package.core-properties+xml"
        roots.append(("rId2", PKG_RT + "core-properties", "docProps/core.xml"))
    if app is not None:
        parts["docProps/app.xml"] = app
        over["docProps/app.xml"] = OX + "extended-properties+xml"
        roots.append(("rId3", RT + "extended-properties", "docProps/app.xml"))
    if custom is not None:
        parts["docProps/custom.xml"] = custom
        over["docProps/custom.xml"] = OX + "custom-properties+xml"
        roots.append(("rId4", RT + "custom-properties", "docProps/custom.xml"))
    roots.extend(root_rels)
    parts["_rels/.rels"] = rels(roots)
    for name, data, ct in extra:
        parts[name] = data
        if ct:
            over[name] = ct
    return pack(parts, over, {"jpeg": "image/jpeg"})


def core_xml(**fields):
    body = "".join(f"<{k}>{v}</{k}>" for k, v in fields.items())
    return (DECL + '<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" '
            'xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:dcterms="http://purl.org/dc/terms/" '
            'xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance">' + body + '</cp:coreProperties>')


def xlsx(sheets, *, strings=(), styles=None, names="", workbook_pr="", extra_wb="", extra_rels=(), extra=(),
         main_ct=OX + "spreadsheetml.sheet.main+xml", sheet_rels=None, root_rels=()):
    """sheets: (name, xml or None for a chartsheet, state, kind) with kind worksheet/chartsheet/xlMacrosheet."""
    parts, over, wrels, entries = {}, {}, [], []
    for i, (name, xml, state, kind) in enumerate(sheets, 1):
        st = f' state="{state}"' if state else ""
        entries.append(f'<sheet name="{name}" sheetId="{i}"{st} r:id="s{i}"/>')
        folder = {"worksheet": "worksheets", "chartsheet": "chartsheets", "xlMacrosheet": "macrosheets"}[kind]
        fname = f"{folder}/sheet{i}.xml"
        typ = (MSRT if kind == "xlMacrosheet" else RT) + kind
        wrels.append((f"s{i}", typ, fname))
        parts["xl/" + fname] = xml if xml else DECL + f'<chartsheet xmlns="{S}" xmlns:r="{R}"><sheetPr/></chartsheet>'
        over["xl/" + fname] = {"worksheet": OX + "spreadsheetml.worksheet+xml",
                               "chartsheet": OX + "spreadsheetml.chartsheet+xml",
                               "xlMacrosheet": "application/vnd.ms-excel.macrosheet+xml"}[kind]
        if sheet_rels and i in sheet_rels:
            parts[f"xl/{folder}/_rels/sheet{i}.xml.rels"] = rels(sheet_rels[i])
    if strings:
        sst = "".join(s if s.startswith("<si>") else f"<si><t xml:space=\"preserve\">{s}</t></si>" for s in strings)
        parts["xl/sharedStrings.xml"] = DECL + f'<sst xmlns="{S}" count="{len(strings)}" uniqueCount="{len(strings)}">{sst}</sst>'
        over["xl/sharedStrings.xml"] = OX + "spreadsheetml.sharedStrings+xml"
        wrels.append(("rSst", RT + "sharedStrings", "sharedStrings.xml"))
    if styles:
        parts["xl/styles.xml"] = styles
        over["xl/styles.xml"] = OX + "spreadsheetml.styles+xml"
        wrels.append(("rStyles", RT + "styles", "styles.xml"))
    wrels.extend(extra_rels)
    parts["xl/workbook.xml"] = (DECL + f'<workbook xmlns="{S}" xmlns:r="{R}">{workbook_pr}<sheets>{"".join(entries)}</sheets>'
                                f'{names}{extra_wb}</workbook>')
    over["xl/workbook.xml"] = main_ct
    parts["xl/_rels/workbook.xml.rels"] = rels(wrels)
    parts["_rels/.rels"] = rels([("rId1", RT + "officeDocument", "xl/workbook.xml")] + list(root_rels))
    for name, data, ct in extra:
        parts[name] = data
        if ct:
            over[name] = ct
    order = ["xl/workbook.xml"] + [n for n in parts if n != "xl/workbook.xml"]
    return pack(parts, over, order=order)


def sheet(rows_xml, before="", after=""):
    return DECL + f'<worksheet xmlns="{S}" xmlns:r="{R}">{before}<sheetData>{rows_xml}</sheetData>{after}</worksheet>'


PRES_NS = f'xmlns:a="{A}" xmlns:r="{R}" xmlns:p="{P}"'


def pptx(slides, *, layout_name="Title and Content", media=(), main_ct=OX + "presentationml.presentation.main+xml",
         pres_extra="", pres_rels=(), extra=()):
    """slides: dicts with xml (the p:spTree inner XML), show, notes (list of paragraph texts), rels (extra)."""
    parts, over = {}, {}
    prels, ids = [("rMaster", RT + "slideMaster", "slideMasters/slideMaster1.xml")], []
    parts["ppt/slideMasters/slideMaster1.xml"] = (DECL + f'<p:sldMaster {PRES_NS}><p:cSld><p:spTree/></p:cSld>'
                                                  '<p:sldLayoutIdLst><p:sldLayoutId id="2147483649" r:id="rL"/></p:sldLayoutIdLst></p:sldMaster>')
    over["ppt/slideMasters/slideMaster1.xml"] = OX + "presentationml.slideMaster+xml"
    parts["ppt/slideMasters/_rels/slideMaster1.xml.rels"] = rels([("rL", RT + "slideLayout", "../slideLayouts/slideLayout1.xml")])
    parts["ppt/slideLayouts/slideLayout1.xml"] = DECL + f'<p:sldLayout {PRES_NS}><p:cSld name="{layout_name}"><p:spTree/></p:cSld></p:sldLayout>'
    over["ppt/slideLayouts/slideLayout1.xml"] = OX + "presentationml.slideLayout+xml"
    parts["ppt/slideLayouts/_rels/slideLayout1.xml.rels"] = rels([("rM", RT + "slideMaster", "../slideMasters/slideMaster1.xml")])
    for i, s in enumerate(slides, 1):
        show = ' show="0"' if s.get("show") is False else ""
        parts[f"ppt/slides/slide{i}.xml"] = DECL + f'<p:sld {PRES_NS}{show}><p:cSld><p:spTree>{s["xml"]}</p:spTree></p:cSld>{s.get("tail", "")}</p:sld>'
        over[f"ppt/slides/slide{i}.xml"] = OX + "presentationml.slide+xml"
        srels = [("rLayout", RT + "slideLayout", "../slideLayouts/slideLayout1.xml")] + list(s.get("rels", ()))
        if s.get("notes") is not None:
            paras = "".join(f"<a:p><a:r><a:t>{t}</a:t></a:r></a:p>" for t in s["notes"])
            parts[f"ppt/notesSlides/notesSlide{i}.xml"] = (
                DECL + f'<p:notes {PRES_NS}><p:cSld><p:spTree>'
                '<p:sp><p:nvSpPr><p:cNvPr id="2" name="Slide Image"/><p:cNvSpPr/><p:nvPr><p:ph type="sldImg"/></p:nvPr></p:nvSpPr></p:sp>'
                f'<p:sp><p:nvSpPr><p:cNvPr id="3" name="Notes"/><p:cNvSpPr/><p:nvPr><p:ph type="body" idx="1"/></p:nvPr></p:nvSpPr>'
                f'<p:txBody><a:bodyPr/>{paras}</p:txBody></p:sp></p:spTree></p:cSld></p:notes>')
            over[f"ppt/notesSlides/notesSlide{i}.xml"] = OX + "presentationml.notesSlide+xml"
            parts[f"ppt/notesSlides/_rels/notesSlide{i}.xml.rels"] = rels([("rS", RT + "slide", f"../slides/slide{i}.xml")])
            srels.append(("rNotes", RT + "notesSlide", f"../notesSlides/notesSlide{i}.xml"))
        parts[f"ppt/slides/_rels/slide{i}.xml.rels"] = rels(srels)
        prels.append((f"rS{i}", RT + "slide", f"slides/slide{i}.xml"))
        ids.append(f'<p:sldId id="{255 + i}" r:id="rS{i}"/>')
    for name, data in media:
        parts["ppt/media/" + name] = data
    prels.extend(pres_rels)
    parts["ppt/presentation.xml"] = (DECL + f'<p:presentation {PRES_NS}><p:sldMasterIdLst><p:sldMasterId id="2147483648" r:id="rMaster"/>'
                                     f'</p:sldMasterIdLst><p:sldIdLst>{"".join(ids)}</p:sldIdLst><p:sldSz cx="9144000" cy="6858000"/>'
                                     f'{pres_extra}</p:presentation>')
    over["ppt/presentation.xml"] = main_ct
    parts["ppt/_rels/presentation.xml.rels"] = rels(prels)
    parts["_rels/.rels"] = rels([("rId1", RT + "officeDocument", "ppt/presentation.xml")])
    for name, data, ct in extra:
        parts[name] = data
        if ct:
            over[name] = ct
    return pack(parts, over)


def sp(id_, name, paras, ph=None):
    """A text shape: paras are (text, level) pairs."""
    phx = f'<p:ph type="{ph}"/>' if ph and ph != "obj" else ("<p:ph idx=\"1\"/>" if ph == "obj" else "")
    body = "".join(f'<a:p>{f"<a:pPr lvl=\"{lvl}\"/>" if lvl else ""}<a:r><a:t>{t}</a:t></a:r></a:p>' for t, lvl in paras)
    return (f'<p:sp><p:nvSpPr><p:cNvPr id="{id_}" name="{name}"/><p:cNvSpPr/><p:nvPr>{phx}</p:nvPr></p:nvSpPr><p:spPr/>'
            f'<p:txBody><a:bodyPr/>{body}</p:txBody></p:sp>')


def vsdx(pages, masters=(), main_ct="application/vnd.ms-visio.drawing.main+xml", extra=(), doc_rels=()):
    """pages: (name, background, contents xml); masters: (id, name, shapes xml)."""
    parts = {"visio/document.xml": DECL + f'<VisioDocument xmlns="{VISIO}" xmlns:r="{R}"/>'}
    over = {"visio/document.xml": main_ct}
    drels = [("rPages", VISIO_RT + "pages", "pages/pages.xml")]
    plist = []
    prels = []
    for i, (name, bg, contents) in enumerate(pages, 1):
        b = ' Background="1"' if bg else ""
        plist.append(f'<Page ID="{i - 1}" NameU="{name}" Name="{name}"{b}><Rel r:id="p{i}"/></Page>')
        prels.append((f"p{i}", VISIO_RT + "page", f"page{i}.xml"))
        parts[f"visio/pages/page{i}.xml"] = DECL + f'<PageContents xmlns="{VISIO}" xmlns:r="{R}">{contents}</PageContents>'
        over[f"visio/pages/page{i}.xml"] = "application/vnd.ms-visio.page+xml"
    parts["visio/pages/pages.xml"] = DECL + f'<Pages xmlns="{VISIO}" xmlns:r="{R}">{"".join(plist)}</Pages>'
    over["visio/pages/pages.xml"] = "application/vnd.ms-visio.pages+xml"
    parts["visio/pages/_rels/pages.xml.rels"] = rels(prels)
    if masters:
        mlist, mrels = [], []
        for i, (mid, name, shapes) in enumerate(masters, 1):
            mlist.append(f'<Master ID="{mid}" NameU="{name}" Name="{name}"><Rel r:id="m{i}"/></Master>')
            mrels.append((f"m{i}", VISIO_RT + "master", f"master{i}.xml"))
            parts[f"visio/masters/master{i}.xml"] = DECL + f'<MasterContents xmlns="{VISIO}" xmlns:r="{R}"><Shapes>{shapes}</Shapes></MasterContents>'
            over[f"visio/masters/master{i}.xml"] = "application/vnd.ms-visio.master+xml"
        parts["visio/masters/masters.xml"] = DECL + f'<Masters xmlns="{VISIO}" xmlns:r="{R}">{"".join(mlist)}</Masters>'
        over["visio/masters/masters.xml"] = "application/vnd.ms-visio.masters+xml"
        parts["visio/masters/_rels/masters.xml.rels"] = rels(mrels)
        drels.append(("rMasters", VISIO_RT + "masters", "masters/masters.xml"))
    drels.extend(doc_rels)
    parts["visio/_rels/document.xml.rels"] = rels(drels)
    parts["_rels/.rels"] = rels([("rId1", VISIO_RT + "document", "visio/document.xml")])
    for name, data, ct in extra:
        parts[name] = data
        if ct:
            over[name] = ct
    return pack(parts, over)


RED, BLUE = png(255, 0, 0), png(0, 0, 255)


def wp(text="", style=None, ppr="", runs=None):
    """A paragraph; runs replaces the single run of text."""
    p = (f'<w:pStyle w:val="{style}"/>' if style else "") + ppr
    pp = f"<w:pPr>{p}</w:pPr>" if p else ""
    return f'<w:p>{pp}{runs if runs is not None else run(text)}</w:p>'


def run(text, rpr=""):
    if text == "":
        return ""
    r = f"<w:rPr>{rpr}</w:rPr>" if rpr else ""
    return f'<w:r>{r}<w:t xml:space="preserve">{text}</w:t></w:r>'


def para(text, style="Normal", heading=None, list_level=None, images=None, comments=None):
    b = {"type": "paragraph", "text": text}
    if style:
        b["style"] = style
    if heading:
        b["heading"] = heading
    if list_level is not None:
        b["list_level"] = list_level
    if images is not None:
        b["images"] = images
    if comments is not None:
        b["comments"] = comments
    return b


def table(rows):
    return {"type": "table", "rows": [{"cells": cells} for cells in rows]}


def cell(blocks, span=1, merged=False):
    c = {"blocks": blocks, "col_span": span}
    if merged:
        c["merged"] = True
    return c


def tc(inner, tcpr=""):
    return f'<w:tc>{f"<w:tcPr>{tcpr}</w:tcPr>" if tcpr else ""}{inner}</w:tc>'


def docx_result(body, **kw):
    r = {"valid": True, "problems": [], "body": body, "headers": [], "footers": [], "footnotes": [], "endnotes": [],
         "comments": [], "revisions": [], "images": []}
    r.update(kw)
    return r


def invalid(problem):
    return {"valid": False, "problems": [problem]}


def img(part, data, ct="image/png", with_data=False):
    d = {"part": part, "content_type": ct, "size": len(data), "sha256": sha(data)}
    if with_data:
        d["data"] = b64(data)
    return d


def bad_files(sample=None, main="word/document.xml"):
    """Files that break the package rules, made from a sample package of the operation's kind and its main part."""
    z = zipfile.ZipFile(BytesIO(sample or docx(wp("x"))))
    entries = [(n, z.read(n)) for n in z.namelist()]
    doc = next(d for n, d in entries if n == main)
    root = doc.index(b"?>") + 2
    with_dtd = [(n, (b'<?xml version="1.0"?>\n<!DOCTYPE r [<!ENTITY x SYSTEM "file:///etc/passwd">]>' + d[root:]) if n == main else d)
                for n, d in entries]
    broken = [(n, d[:d.rindex(b"</")] if n == main else d) for n, d in entries]
    traversal = entries + [("../evil.xml", b"<x/>")]
    dup = entries + [(main.upper(), doc)]
    missing = [(n, d) for n, d in entries if n != main]
    bomb = entries + [(main.split("/")[0] + "/media/zeros.bin", b"\0" * (2 << 20))]
    huge = bytearray(raw_zip(entries))
    i = huge.index(b"PK\x01\x02")
    struct.pack_into("<I", huge, i + 24, 300_000_000)
    cfb = bytes.fromhex("D0CF11E0A1B11AE1") + bytes(504)
    enc = cfb + "EncryptedPackage".encode("utf-16-le") + bytes(64)
    return [
        ("text, not a package", b"hello, world", "not_package"),
        ("binary Word document (OLE compound file)", cfb, "legacy"),
        ("password-protected document", enc, "encrypted"),
        ("part name with ..", raw_zip(traversal), "part_name"),
        ("part names equal but for case", raw_zip(dup), "part_name"),
        ("XML part with a DOCTYPE and an external entity", raw_zip(with_dtd), "dtd"),
        ("XML that does not parse", raw_zip(broken), "malformed"),
        ("main part missing", raw_zip(missing), "malformed"),
        ("a part inflating 1000 times past 1 MiB", raw_zip(bomb), "ratio"),
        ("a part declaring 300000000 bytes", bytes(huge), "too_large"),
    ]

def c(ref, value=None, t=None, s=None, f=None, inline=None):
    attrs = f' r="{ref}"' + (f' t="{t}"' if t else "") + (f' s="{s}"' if s is not None else "")
    inner = (f"<f{f[1]}>{f[0]}</f>" if isinstance(f, tuple) else (f"<f>{f}</f>" if f else "")) + \
        (f"<v>{value}</v>" if value is not None else "") + (f"<is>{inline}</is>" if inline else "")
    return f"<c{attrs}>{inner}</c>"


def xc(ref, typ, value=None, formula=None, date=None, style=None):
    d = {"ref": ref, "type": typ}
    if value is not None:
        d["value"] = value
    if formula is not None:
        d["formula"] = formula
    if date is not None:
        d["date"] = date
    if style is not None:
        d["style"] = style
    return d
