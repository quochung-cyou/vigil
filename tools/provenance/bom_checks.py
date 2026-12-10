"""Verified means indexed (M-04): every BOM row marked "verified" cites indexed datasheets.

vigil-hw writes both files (vigil_robot_files): hardware/robot/BOM.md, whose last column
lists the datasheet ids a row's numbers come from, and hardware/DATASHEETS.md, one
section per id ("## Title (id)") with the file's sha256 or the URL that was read, and a
table of the numbers taken from it. This check reads the committed files independently
of the generator: a "verified" row must cite at least one id, and every cited id must
have a section with a sha256 or a URL and at least one number row.
"""
from __future__ import annotations

import re
from pathlib import Path

from findings import Finding

BOM = Path("hardware/robot/BOM.md")
INDEX = Path("hardware/DATASHEETS.md")
SECTION = re.compile(r"^## .*\(([\w.-]+)\)\s*$", re.M)


def bom_rows(text: str) -> list[dict[str, str]]:
    rows, header = [], None
    for line in text.splitlines():
        if not line.startswith("|"):
            header = None if not line.strip() else header
            continue
        cells = [c.strip() for c in line.strip().strip("|").split("|")]
        if header is None:
            header = [c.lower() for c in cells]
            continue
        if set("".join(cells)) <= set("-: "):
            continue
        rows.append(dict(zip(header, cells)))
    return rows


def index_sections(text: str) -> dict[str, str]:
    """Datasheet id -> its section text."""
    marks = list(SECTION.finditer(text))
    return {m.group(1): text[m.end(): marks[i + 1].start() if i + 1 < len(marks) else len(text)]
            for i, m in enumerate(marks)}


def says_verified(status: str) -> bool:
    s = status.lower()
    return s.startswith("verified") or " verified" in s


def check_bom_index(root: Path) -> list[Finding]:
    bom = root / BOM
    if not bom.is_file():
        return []
    sections = index_sections((root / INDEX).read_text()) if (root / INDEX).is_file() else {}
    found = []
    for row in bom_rows(bom.read_text()):
        if not says_verified(row.get("status", "")):
            continue
        sub = row.get("subsystem", "?")
        cited = [c.strip() for c in re.split(r"[,;]", row.get("datasheets", "")) if c.strip() not in ("", "–", "-")]
        if not cited:
            found.append(Finding("M-04", "bom-index", sub, f"BOM says '{row.get('status')}' but cites no datasheet"))
            continue
        for ds in cited:
            body = sections.get(ds)
            if body is None:
                found.append(Finding("M-04", "bom-index", f"{sub}:{ds}", f"cites {ds}, which {INDEX} does not index"))
            elif not re.search(r"^- (sha256|url): \S", body, re.M):
                found.append(Finding("M-04", "bom-index", f"{sub}:{ds}", f"{ds} has neither a sha256 nor a URL"))
            elif not re.search(r"^\| (?!quantity\b|---)[^|]+\|[^|]+\|", body, re.M):
                found.append(Finding("M-04", "bom-index", f"{sub}:{ds}", f"{ds} lists no number taken from it"))
    return found


CHECKS = {"bom-index": check_bom_index}
