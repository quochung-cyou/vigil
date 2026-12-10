#!/usr/bin/env python3
"""Plain text of a JATS full-text XML article (Europe PMC's
/webservices/rest/<PMCID>/fullTextXML), for quoting a paper's methods.

  tools/vitals/jats_text.py ARTICLE.xml [--grep WORD] > article.txt
  tools/vitals/jats_text.py --check

Prints each section title and its paragraphs, then the reference list and
the tables (caption and cells, tab-separated). Uses only the standard
library's XML parser on the file (it never fetches anything). With --grep,
prints only the paragraphs (with their section title) that contain WORD,
case-insensitive.
"""

import argparse
import re
import sys
import xml.etree.ElementTree as ET


def text(e) -> str:
    return re.sub(r"\s+", " ", "".join(e.itertext())).strip()


def blocks(root):
    """(kind, title, text) blocks in document order: paragraphs, then references, then tables."""
    out = []
    for sec in root.iter("sec"):
        t = sec.find("title")
        title = text(t) if t is not None else ""
        for p in sec.findall("p"):
            out.append(("p", title, text(p)))
    for ref in root.iter("ref"):
        out.append(("ref", ref.get("id", ""), text(ref)))
    for tw in root.iter("table-wrap"):
        cap = tw.find("caption")
        rows = ["\t".join(text(c) for c in tr) for tr in tw.iter("tr")]
        out.append(("table", text(cap) if cap is not None else tw.get("id", ""), "\n".join(rows)))
    return out


def render(root, grep=None) -> str:
    lines = []
    last = None
    for kind, title, body in blocks(root):
        if grep and grep.lower() not in body.lower():
            continue
        head = {"p": title, "ref": "References", "table": "Table: " + title}[kind]
        if head != last:
            lines.append(f"=== {head}")
            last = head
        lines.append(body if kind != "ref" else f"[{title}] {body}")
        lines.append("")
    return "\n".join(lines)


def check() -> int:
    xml = (
        "<article><body><sec><title>Methods</title><p>Band-pass 0.1 to 0.5 Hz.</p>"
        "<p>Other  text\n here.</p></sec></body><back><ref-list><ref id='CR1'>Smith J. A paper. 2020.</ref></ref-list></back>"
        "<table-wrap id='T1'><caption>Results</caption><table><tr><td>a</td><td>1</td></tr></table></table-wrap></article>"
    )
    root = ET.fromstring(xml)
    out = render(root)
    assert "=== Methods" in out and "Band-pass 0.1 to 0.5 Hz." in out and "Other text here." in out, out
    assert "[CR1] Smith J. A paper. 2020." in out and "a\t1" in out and "=== Table: Results" in out, out
    g = render(root, grep="band-pass")
    assert "Band-pass" in g and "Other text" not in g and "Smith" not in g, g
    print("check: OK")
    return 0


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("xml", nargs="?")
    ap.add_argument("--grep")
    ap.add_argument("--check", action="store_true")
    a = ap.parse_args()
    if a.check:
        return check()
    if not a.xml:
        ap.error("ARTICLE.xml is required")
    sys.stdout.write(render(ET.parse(a.xml).getroot(), a.grep))
    return 0


if __name__ == "__main__":
    sys.exit(main())
