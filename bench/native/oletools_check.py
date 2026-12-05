"""The 消毒 reference: oletools 0.60.2 (oleid, olevba, msodde) on the files bench/oletools writes.

Usage: python -I native/oletools_check.py <dir> [<n>...]. For each <n>-in.<ext> and <n>-out.<ext> it prints what
oleid, olevba, oleobj and msodde find: VBA and Excel 4.0 macros, OLE parts (embedded objects and VBA projects),
fields msodde does not know to be harmless (DDE and the like), OLE object pools and external relationships.
oleid counts every external relationship, hyperlinks included, and the default sanitize keeps hyperlinks, so the
external relationships that are hyperlinks are counted apart from a ZIP listing of the .rels parts. The run fails
when an output still has macros, an OLE part, such a field, an object pool or a non-hyperlink external relationship, except the
outputs numbered in the arguments (cases whose params remove less, such as hyperlinks only).
"""
import os
import re
import sys
import zipfile

from oletools import msodde, oleid, oleobj
from oletools.olevba import VBA_Parser

EXTERNAL = re.compile(rb'<Relationship\b[^>]*TargetMode="External"[^>]*>')


def hyperlinks(path):
    try:
        z = zipfile.ZipFile(path)
    except zipfile.BadZipFile:
        return 0
    n = 0
    for name in z.namelist():
        if name.endswith(".rels"):
            n += sum(1 for m in EXTERNAL.finditer(z.read(name)) if b"/hyperlink\"" in m.group())
    return n


def findings(path):
    found, bad = [], False
    # oleid.OleID.check returns Indicator objects with an id and a value (oletools 0.60.2 oleid.py).
    ind = {i.id: i.value for i in oleid.OleID(path).check()}
    ext = ind.get("ext_rels") or 0
    links = hyperlinks(path)
    if ext:
        found.append(f"ext_rels={ext} (hyperlinks {links})")
        bad |= ext > links
    if ind.get("ObjectPool"):
        found.append("ObjectPool")
        bad = True
    # oleobj.find_ole yields an OleFileIO per OLE part of a package, None when it cannot open one (oletools 0.60.2 oleobj.py).
    ole = sum(1 for o in oleobj.find_ole(path, None) if o is not None)
    if ole:
        found.append(f"oleobj:{ole}")
        bad = True
    vp = VBA_Parser(path)
    for kind, present in (("vba", vp.detect_vba_macros()), ("xlm", vp.detect_xlm_macros())):
        if present:
            found.append(f"olevba:{kind}")
            bad = True
    vp.close()
    try:
        dde = (msodde.process_file(path, msodde.FIELD_FILTER_BLACKLIST) or "").strip()
    except Exception as e:  # oletools 0.60.2 msodde raises on formats it does not handle; printed so the gap is visible
        dde, err = "", e
        found.append(f"msodde error {type(err).__name__}")
    if dde:
        found.append(f"dde={dde!r}")
        bad = True
    return found, bad


def main():
    d, kept = sys.argv[1], set(sys.argv[2:])
    failed = []
    for name in sorted(os.listdir(d)):
        found, bad = findings(os.path.join(d, name))
        print(f"{name}\t{', '.join(found) or 'clean'}")
        if "-out." in name and bad and name.split("-")[0] not in kept:
            failed.append(name)
    if failed:
        print("not clean:", " ".join(failed))
        sys.exit(1)


main()
