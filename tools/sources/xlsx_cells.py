#!/usr/bin/env python3
"""The cells of an .xlsx workbook, read with the standard library only, for quoting a downloaded
source table (a survey's published tables, say) by sheet and cell.

  python3 -I tools/sources/xlsx_cells.py BOOK.xlsx --sheets
  python3 -I tools/sources/xlsx_cells.py BOOK.xlsx --dump SHEET [--range A1:H40]
  python3 -I tools/sources/xlsx_cells.py BOOK.xlsx --cells SHEET REF [REF ...] [--mean]
  python3 -I tools/sources/xlsx_cells.py BOOK.xlsx --grep TEXT [--sheet SHEET]
  python3 -I tools/sources/xlsx_cells.py --check            self-test on a synthetic workbook (or --self-test)

Every output starts with the file's name and sha256. --sheets lists the sheets in workbook order:
index, name, part, state (visible, hidden or veryHidden). --dump prints a sheet's non-empty cells,
one per line, tab-separated: ref, type, value, number format, then any flags (formula, hidden-row,
hidden-col); then its merged ranges. --cells prints the named cells the same way, an empty one as
`(empty)`; a cell inside a merged range also names the range and its top-left cell's value. --mean
adds the exact mean of the named cells (numbers only), from their stored decimal text, with no
float rounding. --grep prints the cells, of every sheet or one, whose text contains TEXT
(case-insensitive).

Values are as stored. A number is its <v> text exactly: the sheet may display it rounded, by the
number format printed beside it. Strings have \\, newline, CR and tab escaped as \\\\, \\n, \\r
and \\t, and OOXML's _xHHHH_ escapes decoded. The type is the cell's own t attribute: n number
(the default), s shared string, inlineStr, str (a formula's string result), b boolean, e error,
d ISO date.

The workbook is untrusted data. It is opened as a zip and read, never extracted or run, and
nothing is fetched. A part larger than MAX_PART bytes, not UTF-8, or with a DOCTYPE or ENTITY
declaration (an .xlsx part never has one) is refused. Exit 0, or 2 with a message on any refusal.
"""
from __future__ import annotations

import argparse
import hashlib
import io
import posixpath
import re
import sys
import tempfile
import xml.etree.ElementTree as ET
import zipfile
from dataclasses import dataclass, field
from decimal import Decimal, InvalidOperation, localcontext
from fractions import Fraction
from pathlib import Path

MAX_PART = 64 * 1024 * 1024
"""The largest part (decompressed) read from a workbook, in bytes."""

BUILTIN_FORMATS = {
    0: "General", 1: "0", 2: "0.00", 3: "#,##0", 4: "#,##0.00", 9: "0%", 10: "0.00%", 11: "0.00E+00",
    12: "# ?/?", 13: "# ??/??", 14: "mm-dd-yy", 15: "d-mmm-yy", 16: "d-mmm", 17: "mmm-yy", 18: "h:mm AM/PM",
    19: "h:mm:ss AM/PM", 20: "h:mm", 21: "h:mm:ss", 22: "m/d/yy h:mm", 37: "#,##0 ;(#,##0)",
    38: "#,##0 ;[Red](#,##0)", 39: "#,##0.00;(#,##0.00)", 40: "#,##0.00;[Red](#,##0.00)", 45: "mm:ss",
    46: "[h]:mm:ss", 47: "mmss.0", 48: "##0.0E+0", 49: "@",
}
"""ECMA-376 Part 1, 18.8.30: the number formats an id below 164 means without a numFmt element."""

REF = re.compile(r"^\$?([A-Z]{1,3})\$?([1-9][0-9]*)$")
XESC = re.compile(r"_x([0-9A-Fa-f]{4})_")


class BookError(Exception):
    """A workbook, sheet, cell or request this reader refuses."""


def local(tag: str) -> str:
    return tag.rsplit("}", 1)[-1]


def kids(e: ET.Element, name: str) -> list[ET.Element]:
    return [c for c in e if local(c.tag) == name]


def kid(e: ET.Element, name: str) -> ET.Element | None:
    found = kids(e, name)
    return found[0] if found else None


def grandkids(e: ET.Element, outer: str, inner: str) -> list[ET.Element]:
    """The <inner> children of every <outer> child of e (<sheets><sheet>, <cellXfs><xf>, ...)."""
    return [c for o in kids(e, outer) for c in kids(o, inner)]


def rel_id(e: ET.Element) -> str | None:
    """The namespaced r:id of a sheet element (transitional or strict namespace)."""
    for k, v in e.attrib.items():
        if k.startswith("{") and local(k) == "id":
            return v
    return None


def parse_ref(ref: str) -> tuple[int, int]:
    """(row, column), both from 1, of an A1 reference."""
    m = REF.match(ref.strip().upper())
    if not m:
        raise BookError(f"not a cell reference: {ref!r}")
    col = 0
    for ch in m.group(1):
        col = col * 26 + ord(ch) - 64
    return int(m.group(2)), col


def col_letters(col: int) -> str:
    s = ""
    while col:
        col, r = divmod(col - 1, 26)
        s = chr(65 + r) + s
    return s


def make_ref(row: int, col: int) -> str:
    return f"{col_letters(col)}{row}"


def parse_range(text: str) -> tuple[int, int, int, int]:
    """(top row, left column, bottom row, right column) of A1:C3, or of one cell."""
    a, _, b = text.partition(":")
    r1, c1 = parse_ref(a)
    r2, c2 = parse_ref(b) if b else (r1, c1)
    return min(r1, r2), min(c1, c2), max(r1, r2), max(c1, c2)


def in_range(row: int, col: int, rng: tuple[int, int, int, int]) -> bool:
    return rng[0] <= row <= rng[2] and rng[1] <= col <= rng[3]


def overlaps(a: tuple[int, int, int, int], b: tuple[int, int, int, int]) -> bool:
    return a[0] <= b[2] and b[0] <= a[2] and a[1] <= b[3] and b[1] <= a[3]


def show(s: str) -> str:
    return s.replace("\\", "\\\\").replace("\n", "\\n").replace("\r", "\\r").replace("\t", "\\t")


def unescape(s: str) -> str:
    return XESC.sub(lambda m: chr(int(m.group(1), 16)), s)


def rich_text(e: ET.Element) -> str:
    """The text of a shared string <si> or an inline <is>: its <t>, or its runs' <t>, never the
    phonetic guide (<rPh>)."""
    out = []
    for c in e:
        if local(c.tag) == "t":
            out.append(c.text or "")
        elif local(c.tag) == "r":
            out += [t.text or "" for t in kids(c, "t")]
    return unescape("".join(out))


def exact_decimal(x: Fraction) -> tuple[str, bool]:
    """x as decimal text, and whether it is exact (else 30 significant digits, rounded half-even)."""
    d, twos, fives = x.denominator, 0, 0
    while d % 2 == 0:
        d, twos = d // 2, twos + 1
    while d % 5 == 0:
        d, fives = d // 5, fives + 1
    if d == 1:
        k = max(twos, fives)
        n = abs(x.numerator) * 10**k // x.denominator
        digits = str(n).rjust(k + 1, "0")
        text = digits[:-k] + "." + digits[-k:] if k else digits
        return ("-" if x < 0 else "") + text, True
    with localcontext() as ctx:
        ctx.prec = 30
        return str(Decimal(x.numerator) / Decimal(x.denominator)), False


@dataclass
class Cell:
    ref: str
    row: int
    col: int
    type: str
    value: str
    fmt: str
    flags: list[str] = field(default_factory=list)

    def line(self) -> str:
        return "\t".join([self.ref, self.type, show(self.value), self.fmt] + ([",".join(self.flags)] if self.flags else []))


@dataclass
class Sheet:
    index: int
    name: str
    part: str
    state: str


class Book:
    """A workbook's sheets, shared strings and number formats, read from the zip in memory."""

    def __init__(self, path: Path | str, max_part: int = MAX_PART):
        self.path = Path(path)
        data = self.path.read_bytes()
        self.sha256 = hashlib.sha256(data).hexdigest()
        self.max_part = max_part
        try:
            self.zip = zipfile.ZipFile(io.BytesIO(data))
        except zipfile.BadZipFile as e:
            raise BookError(f"{self.path.name}: not an .xlsx (zip) file: {e}") from None
        book_part = self.target("", "_rels/.rels", "/officeDocument") or "xl/workbook.xml"
        rels = posixpath.join(posixpath.dirname(book_part), "_rels", posixpath.basename(book_part) + ".rels")
        targets = self.rels(posixpath.dirname(book_part), rels)
        book = self.xml(book_part)
        self.sheets: list[Sheet] = []
        for i, s in enumerate(grandkids(book, "sheets", "sheet"), 1):
            rid = rel_id(s)
            if rid not in targets:
                raise BookError(f"{book_part}: sheet {s.get('name')!r} has no relationship {rid!r}")
            self.sheets.append(Sheet(i, s.get("name", ""), targets[rid][1], s.get("state", "visible")))
        by_type = {t: p for t, p in targets.values()}
        strings = next((p for t, p in by_type.items() if t.endswith("/sharedStrings")), None)
        self.strings = [rich_text(si) for si in kids(self.xml(strings), "si")] if strings else []
        styles = next((p for t, p in by_type.items() if t.endswith("/styles")), None)
        self.formats = self.read_formats(styles) if styles else []

    def part(self, name: str) -> bytes:
        try:
            info = self.zip.getinfo(name)
        except KeyError:
            raise BookError(f"{self.path.name}: no part {name}") from None
        if info.file_size > self.max_part:
            raise BookError(f"{self.path.name}: part {name} is {info.file_size} bytes, over {self.max_part}")
        with self.zip.open(info) as f:
            data = f.read(self.max_part + 1)
        if len(data) > self.max_part:
            raise BookError(f"{self.path.name}: part {name} is over {self.max_part} bytes")
        return data

    def xml(self, name: str) -> ET.Element:
        data = self.part(name)
        if b"\x00" in data[:4] or data[:2] in (b"\xff\xfe", b"\xfe\xff"):
            raise BookError(f"{self.path.name}: part {name} is not UTF-8")
        if b"<!DOCTYPE" in data or b"<!ENTITY" in data:
            raise BookError(f"{self.path.name}: part {name} declares a DOCTYPE or ENTITY; an .xlsx part never does")
        try:
            return ET.fromstring(data)
        except ET.ParseError as e:
            raise BookError(f"{self.path.name}: part {name} is not well-formed XML: {e}") from None

    def rels(self, base: str, rels_part: str) -> dict[str, tuple[str, str]]:
        """Id -> (type, part path) of a .rels part; targets relative to base, or from the root if /."""
        out = {}
        for r in kids(self.xml(rels_part), "Relationship"):
            if r.get("TargetMode") == "External":
                continue
            t = r.get("Target", "")
            path = t.lstrip("/") if t.startswith("/") else posixpath.normpath(posixpath.join(base, t))
            out[r.get("Id", "")] = (r.get("Type", ""), path)
        return out

    def target(self, base: str, rels_part: str, type_suffix: str) -> str | None:
        if rels_part not in self.zip.namelist():
            return None
        return next((p for t, p in self.rels(base, rels_part).values() if t.endswith(type_suffix)), None)

    def read_formats(self, part: str) -> list[str]:
        """Each cell style's (cellXfs index's) number format code."""
        root = self.xml(part)
        custom = {int(n.get("numFmtId", "-1")): n.get("formatCode", "") for n in grandkids(root, "numFmts", "numFmt")}
        out = []
        for xf in grandkids(root, "cellXfs", "xf"):
            i = int(xf.get("numFmtId", "0"))
            out.append(custom.get(i, BUILTIN_FORMATS.get(i, f"builtin:{i}")))
        return out

    def sheet(self, name: str) -> Sheet:
        for s in self.sheets:
            if s.name == name:
                return s
        raise BookError(f"{self.path.name}: no sheet {name!r}; its sheets: " + ", ".join(repr(s.name) for s in self.sheets))

    def cells(self, name: str) -> tuple[dict[tuple[int, int], Cell], list[str]]:
        """A sheet's non-empty cells by (row, column), and its merged ranges."""
        root = self.xml(self.sheet(name).part)
        hidden_cols = set()
        for c in grandkids(root, "cols", "col"):
            if c.get("hidden") in ("1", "true"):
                hidden_cols.update(range(int(c.get("min", "0")), int(c.get("max", "0")) + 1))
        out: dict[tuple[int, int], Cell] = {}
        row_n = 0
        for row in grandkids(root, "sheetData", "row"):
            row_n = int(row.get("r")) if row.get("r") else row_n + 1
            row_hidden = row.get("hidden") in ("1", "true")
            col_n = 0
            for c in kids(row, "c"):
                if c.get("r"):
                    r, col_n = parse_ref(c.get("r"))
                    if r != row_n:
                        raise BookError(f"{self.path.name}: {name}: cell {c.get('r')} is in row {row_n}")
                else:
                    col_n += 1
                cell = self.cell(c, row_n, col_n, name)
                if cell is None:
                    continue
                cell.flags += (["hidden-row"] if row_hidden else []) + (["hidden-col"] if col_n in hidden_cols else [])
                out[(row_n, col_n)] = cell
        merged = [m.get("ref", "") for m in grandkids(root, "mergeCells", "mergeCell")]
        return out, merged

    def cell(self, c: ET.Element, row: int, col: int, sheet: str) -> Cell | None:
        t = c.get("t", "n")
        v, inline, f = kid(c, "v"), kid(c, "is"), kid(c, "f")
        if t == "inlineStr" and inline is not None:
            value = rich_text(inline)
        elif v is None:
            if f is None:
                return None
            value = ""
        elif t == "s":
            try:
                value = self.strings[int(v.text or "")]
            except (ValueError, IndexError):
                raise BookError(f"{self.path.name}: {sheet}: {make_ref(row, col)} names shared string {v.text!r}, "
                                f"of {len(self.strings)}") from None
        else:
            value = unescape(v.text or "") if t == "str" else (v.text or "")
        s = int(c.get("s", "0"))
        fmt = self.formats[s] if s < len(self.formats) else ("General" if s == 0 else f"style:{s}")
        return Cell(make_ref(row, col), row, col, t, value, fmt, ["formula"] if f is not None else [])


def header(book: Book) -> str:
    return f"file\t{book.path.name}\tsha256 {book.sha256}"


def dump(book: Book, sheet: str, rng: str | None = None) -> list[str]:
    cells, merged = book.cells(sheet)
    box = parse_range(rng) if rng else None
    lines = [c.line() for k, c in sorted(cells.items()) if box is None or in_range(k[0], k[1], box)]
    return lines + [f"merged\t{m}" for m in merged if box is None or overlaps(parse_range(m), box)]


def named(book: Book, sheet: str, refs: list[str]) -> tuple[list[str], list[Cell | None]]:
    cells, merged = book.cells(sheet)
    lines, found = [], []
    for ref in refs:
        row, col = parse_ref(ref)
        cell = cells.get((row, col))
        found.append(cell)
        line = cell.line() if cell else f"{make_ref(row, col)}\t-\t(empty)"
        for m in merged:
            rng = parse_range(m)
            if in_range(row, col, rng) and (row, col) != rng[:2]:
                top = cells.get(rng[:2])
                line += f"\tin merged {m}, top-left {make_ref(*rng[:2])}: " + (show(top.value) if top else "(empty)")
        lines.append(line)
    return lines, found


def mean(cells: list[Cell | None], refs: list[str]) -> list[str]:
    values = []
    for ref, c in zip(refs, cells):
        if c is None or c.type != "n":
            raise BookError(f"--mean: {ref} is not a number (" + (f"type {c.type}: {c.value!r}" if c else "empty") + ")")
        try:
            values.append((c.value, Fraction(Decimal(c.value))))
        except InvalidOperation:
            raise BookError(f"--mean: {ref}'s stored number {c.value!r} does not parse") from None
    if not values:
        raise BookError("--mean: no cells")
    n = len(values)
    total = sum((f for _, f in values), Fraction(0))
    s, _ = exact_decimal(total)
    m, exact = exact_decimal(total / n)
    return [f"mean\t({' + '.join(t for t, _ in values)}) / {n} = {s} / {n} = {m}\t"
            + ("exact" if exact else "rounded to 30 significant digits")]


def grep(book: Book, text: str, sheet: str | None = None) -> list[str]:
    out = []
    for s in [book.sheet(sheet)] if sheet else book.sheets:
        cells, _ = book.cells(s.name)
        out += [f"{s.name}\t{c.line()}" for _, c in sorted(cells.items()) if text.lower() in c.value.lower()]
    return out


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("book", nargs="?", type=Path, help="the .xlsx file")
    mode = ap.add_mutually_exclusive_group()
    mode.add_argument("--sheets", action="store_true", help="list the sheets")
    mode.add_argument("--dump", metavar="SHEET", help="every non-empty cell of SHEET")
    mode.add_argument("--cells", nargs="+", metavar=("SHEET", "REF"), help="SHEET's cells REF ...")
    mode.add_argument("--grep", metavar="TEXT", help="cells whose text contains TEXT")
    mode.add_argument("--check", "--self-test", dest="check", action="store_true", help="self-test")
    ap.add_argument("--range", help="--dump: only cells in this range (A1:H40)")
    ap.add_argument("--sheet", help="--grep: only this sheet")
    ap.add_argument("--mean", action="store_true", help="--cells: also their exact mean")
    a = ap.parse_args(argv)
    if a.check:
        return check()
    if a.book is None or not (a.sheets or a.dump or a.cells or a.grep):
        ap.error("give BOOK and one of --sheets, --dump, --cells, --grep (or --check)")
    if (a.range and not a.dump) or (a.sheet and not a.grep) or (a.mean and not a.cells):
        ap.error("--range goes with --dump, --sheet with --grep, --mean with --cells")
    try:
        book = Book(a.book)
        lines = [header(book)]
        if a.sheets:
            lines += [f"{s.index}\t{s.name}\t{s.part}\t{s.state}" for s in book.sheets]
        elif a.dump:
            lines += dump(book, a.dump, a.range)
        elif a.cells:
            if len(a.cells) < 2:
                raise BookError("--cells needs SHEET and at least one REF")
            got, found = named(book, a.cells[0], a.cells[1:])
            lines += got + (mean(found, a.cells[1:]) if a.mean else [])
        else:
            lines += grep(book, a.grep, a.sheet)
    except (BookError, OSError) as e:
        print(f"xlsx-cells: ERROR: {e}", file=sys.stderr)
        return 2
    print("\n".join(lines))
    return 0


# ---------------------------------------------------------------------------------------------
# --check: a synthetic workbook that exercises every path above

MAIN = "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
RELS = "http://schemas.openxmlformats.org/package/2006/relationships"
OFFICE = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"


def synthetic_parts(doctype: bool = False) -> dict[str, str | bytes]:
    """A small workbook: "Table 1" in worksheets/sheet2.xml (relative target), "Notes" in sheet1.xml
    (absolute target), "Secret" hidden; shared strings with runs, a phonetic guide and _xHHHH_
    escapes; a custom and a built-in number format; inline, formula, boolean and error cells;
    cells and a row without r; a hidden row and column; a merged range; a style-only cell."""
    ws = lambda body, extra="": f'<worksheet xmlns="{MAIN}">{extra}<sheetData>{body}</sheetData></worksheet>'
    sst = ('<si><t>Men</t></si>'
           '<si><r><t>Wo</t></r><r><rPr><b/></rPr><t>men</t></r><rPh sb="0" eb="1"><t>XX</t></rPh></si>'
           '<si><t>Line1_x000D_\nLine2</t></si><si><t xml:space="preserve">Height measured\tby interviewer</t></si>')
    return {
        "[Content_Types].xml": '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"/>',
        "_rels/.rels": f'<Relationships xmlns="{RELS}"><Relationship Id="rId1" '
                       f'Type="{OFFICE}/officeDocument" Target="xl/workbook.xml"/></Relationships>',
        "xl/workbook.xml": f'<workbook xmlns="{MAIN}" xmlns:r="{OFFICE}"><sheets>'
                           '<sheet name="Table 1" sheetId="1" r:id="rId1"/><sheet name="Notes" sheetId="2" r:id="rId2"/>'
                           '<sheet name="Secret" sheetId="3" state="hidden" r:id="rId3"/></sheets></workbook>',
        "xl/_rels/workbook.xml.rels": f'<Relationships xmlns="{RELS}">'
            f'<Relationship Id="rId1" Type="{OFFICE}/worksheet" Target="worksheets/sheet2.xml"/>'
            f'<Relationship Id="rId2" Type="{OFFICE}/worksheet" Target="/xl/worksheets/sheet1.xml"/>'
            f'<Relationship Id="rId3" Type="{OFFICE}/worksheet" Target="worksheets/sheet3.xml"/>'
            f'<Relationship Id="rId4" Type="{OFFICE}/sharedStrings" Target="sharedStrings.xml"/>'
            f'<Relationship Id="rId5" Type="{OFFICE}/styles" Target="styles.xml"/>'
            f'<Relationship Id="rId6" Type="{OFFICE}/hyperlink" Target="https://example.org" TargetMode="External"/>'
            '</Relationships>',
        "xl/sharedStrings.xml": ('<!DOCTYPE x [<!ENTITY a "aaaa">]>' if doctype else "")
                                + f'<sst xmlns="{MAIN}">{sst}</sst>',
        "xl/styles.xml": f'<styleSheet xmlns="{MAIN}"><numFmts><numFmt numFmtId="164" formatCode="0.0"/></numFmts>'
                         '<cellXfs><xf numFmtId="0"/><xf numFmtId="164"/><xf numFmtId="2"/></cellXfs></styleSheet>',
        "xl/worksheets/sheet2.xml": ws(
            '<row r="1"><c r="A1" t="s"><v>0</v></c></row>'
            '<row r="2"><c r="A2" t="inlineStr"><is><t>65-74</t></is></c><c r="B2" s="1"><v>165.23456789012345</v></c>'
            '<c r="C2" s="2"><v>1.65E2</v></c><c r="D2" t="str"><f>A2</f><v>65-74</v></c><c r="E2"><v>1</v></c></row>'
            '<row r="3" hidden="1"><c r="A3" t="s"><v>1</v></c><c r="B3"><v>160</v></c><c r="C3" t="b"><v>1</v></c>'
            '<c r="D3" t="e"><v>#DIV/0!</v></c></row>'
            '<row><c><v>7</v></c><c><v>8</v></c></row>'
            '<row r="6"><c r="A6" s="1"/></row>',
            '<cols><col min="5" max="5" hidden="1"/></cols>') .replace(
            "</sheetData>", '</sheetData><mergeCells count="1"><mergeCell ref="A1:C1"/></mergeCells>'),
        "xl/worksheets/sheet1.xml": ws('<row r="1"><c r="A1" t="s"><v>2</v></c></row><row r="2"><c r="A2" t="s"><v>3</v></c></row>'),
        "xl/worksheets/sheet3.xml": ws('<row r="1"><c r="A1"><v>42</v></c></row>'),
    }


def write_book(path: Path, parts: dict[str, str | bytes]) -> Path:
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as z:
        for name, text in parts.items():
            z.writestr(name, text)
    return path


def check() -> int:
    failures = []

    def expect(name: str, got, want) -> None:
        if got != want:
            failures.append(f"{name}:\n  got  {got!r}\n  want {want!r}")

    def refused(name: str, fn, words: str) -> None:
        try:
            fn()
        except BookError as e:
            if words not in str(e):
                failures.append(f"{name}: refused, but with {e!s:.200}")
            return
        failures.append(f"{name}: not refused")

    with tempfile.TemporaryDirectory(prefix="xlsx-cells-check-") as d:
        path = write_book(Path(d) / "book.xlsx", synthetic_parts())
        book = Book(path)
        expect("sha256", book.sha256, hashlib.sha256(path.read_bytes()).hexdigest())
        expect("sheets", [(s.index, s.name, s.part, s.state) for s in book.sheets],
               [(1, "Table 1", "xl/worksheets/sheet2.xml", "visible"), (2, "Notes", "xl/worksheets/sheet1.xml", "visible"),
                (3, "Secret", "xl/worksheets/sheet3.xml", "hidden")])
        expect("strings", book.strings, ["Men", "Women", "Line1\r\nLine2", "Height measured\tby interviewer"])
        expect("formats", book.formats, ["General", "0.0", "0.00"])
        expect("dump", dump(book, "Table 1"), [
            "A1\ts\tMen\tGeneral", "A2\tinlineStr\t65-74\tGeneral", "B2\tn\t165.23456789012345\t0.0",
            "C2\tn\t1.65E2\t0.00", "D2\tstr\t65-74\tGeneral\tformula", "E2\tn\t1\tGeneral\thidden-col",
            "A3\ts\tWomen\tGeneral\thidden-row", "B3\tn\t160\tGeneral\thidden-row", "C3\tb\t1\tGeneral\thidden-row",
            "D3\te\t#DIV/0!\tGeneral\thidden-row", "A4\tn\t7\tGeneral", "B4\tn\t8\tGeneral", "merged\tA1:C1"])
        expect("range", dump(book, "Table 1", "C3:B2"), [
            "B2\tn\t165.23456789012345\t0.0", "C2\tn\t1.65E2\t0.00", "B3\tn\t160\tGeneral\thidden-row",
            "C3\tb\t1\tGeneral\thidden-row"])
        expect("range crossing a merge", dump(book, "Table 1", "B1:B2"), ["B2\tn\t165.23456789012345\t0.0", "merged\tA1:C1"])
        expect("escapes", dump(book, "Notes"), ["A1\ts\tLine1\\r\\nLine2\tGeneral", "A2\ts\tHeight measured\\tby interviewer\tGeneral"])
        lines, found = named(book, "Table 1", ["b1", "$B$2", "Z99", "A6"])
        expect("cells", lines, ["B1\t-\t(empty)\tin merged A1:C1, top-left A1: Men", "B2\tn\t165.23456789012345\t0.0",
                                "Z99\t-\t(empty)", "A6\t-\t(empty)"])
        expect("mean exact", mean(named(book, "Table 1", ["B2", "B3"])[1], ["B2", "B3"]),
               ["mean\t(165.23456789012345 + 160) / 2 = 325.23456789012345 / 2 = 162.617283945061725\texact"])
        expect("mean exponent", mean(named(book, "Table 1", ["C2", "B3"])[1], ["C2", "B3"]),
               ["mean\t(1.65E2 + 160) / 2 = 325 / 2 = 162.5\texact"])
        expect("mean rounded", mean(named(book, "Table 1", ["A4", "B4", "B3"])[1], ["A4", "B4", "B3"]),
               ["mean\t(7 + 8 + 160) / 3 = 175 / 3 = 58.3333333333333333333333333333\trounded to 30 significant digits"])
        expect("exact negative", exact_decimal(Fraction(-1, 8)), ("-0.125", True))
        expect("exact integer", exact_decimal(Fraction(12)), ("12", True))
        refused("mean of text", lambda: mean(named(book, "Table 1", ["A1"])[1], ["A1"]), "A1 is not a number")
        refused("mean of empty", lambda: mean(named(book, "Table 1", ["Z9"])[1], ["Z9"]), "Z9 is not a number")
        expect("grep", grep(book, "MEN"), ["Table 1\tA1\ts\tMen\tGeneral", "Table 1\tA3\ts\tWomen\tGeneral\thidden-row"])
        expect("grep one sheet", grep(book, "measured", "Notes"), ["Notes\tA2\ts\tHeight measured\\tby interviewer\tGeneral"])
        expect("grep hidden sheet", grep(book, "42"), ["Secret\tA1\tn\t42\tGeneral"])
        refused("unknown sheet", lambda: book.sheet("Table 9"), "no sheet 'Table 9'; its sheets: 'Table 1', 'Notes', 'Secret'")
        refused("bad ref", lambda: parse_ref("1A"), "not a cell reference")
        expect("refs", [make_ref(*parse_ref(r)) for r in ("A1", "Z9", "AA10", "XFD1048576")], ["A1", "Z9", "AA10", "XFD1048576"])

        bad = synthetic_parts()
        bad["xl/worksheets/sheet1.xml"] = bad["xl/worksheets/sheet1.xml"].replace("<v>3</v>", "<v>9</v>")
        refused("string index", lambda: Book(write_book(Path(d) / "index.xlsx", bad)).cells("Notes"), "names shared string '9', of 4")
        bad = synthetic_parts()
        bad["xl/worksheets/sheet3.xml"] = bad["xl/worksheets/sheet3.xml"].replace('r="A1"', 'r="A2"')
        refused("cell in another row", lambda: Book(write_book(Path(d) / "row.xlsx", bad)).cells("Secret"), "cell A2 is in row 1")
        refused("doctype", lambda: Book(write_book(Path(d) / "dtd.xlsx", synthetic_parts(doctype=True))), "DOCTYPE")
        refused("oversize", lambda: Book(path, max_part=200), "over 200")
        bad = synthetic_parts()
        bad["xl/styles.xml"] = "<styleSheet/>".encode("utf-16")
        refused("not utf-8", lambda: Book(write_book(Path(d) / "u16.xlsx", bad)), "not UTF-8")
        bad = synthetic_parts()
        bad["xl/styles.xml"] = "<styleSheet>"
        refused("malformed", lambda: Book(write_book(Path(d) / "bad.xlsx", bad)), "not well-formed")
        bad = synthetic_parts()
        del bad["xl/worksheets/sheet3.xml"]
        refused("missing part", lambda: Book(write_book(Path(d) / "gone.xlsx", bad)).cells("Secret"), "no part xl/worksheets/sheet3.xml")
        bad = synthetic_parts()
        bad["xl/workbook.xml"] = bad["xl/workbook.xml"].replace('r:id="rId3"', 'r:id="rId9"')
        refused("missing relationship", lambda: Book(write_book(Path(d) / "rel.xlsx", bad)), "has no relationship 'rId9'")
        (Path(d) / "plain.xlsx").write_text("not a zip")
        refused("not a zip", lambda: Book(Path(d) / "plain.xlsx"), "not an .xlsx (zip) file")
        bad = synthetic_parts()
        del bad["_rels/.rels"]
        expect("no root rels", [s.name for s in Book(write_book(Path(d) / "norels.xlsx", bad)).sheets], ["Table 1", "Notes", "Secret"])

        def cli(argv: list[str]) -> tuple[int, str, str]:
            out, err = io.StringIO(), io.StringIO()
            real = sys.stdout, sys.stderr
            sys.stdout, sys.stderr = out, err
            try:
                code = main(argv)
            except SystemExit as e:
                code = e.code
            finally:
                sys.stdout, sys.stderr = real
            return code, out.getvalue(), err.getvalue()

        head = f"file\tbook.xlsx\tsha256 {book.sha256}"
        expect("cli sheets", cli([str(path), "--sheets"]), (0, "\n".join([
            head, "1\tTable 1\txl/worksheets/sheet2.xml\tvisible", "2\tNotes\txl/worksheets/sheet1.xml\tvisible",
            "3\tSecret\txl/worksheets/sheet3.xml\thidden"]) + "\n", ""))
        expect("cli cells mean", cli([str(path), "--cells", "Table 1", "B3", "C2", "--mean"]), (0, "\n".join([
            head, "B3\tn\t160\tGeneral\thidden-row", "C2\tn\t1.65E2\t0.00",
            "mean\t(160 + 1.65E2) / 2 = 325 / 2 = 162.5\texact"]) + "\n", ""))
        expect("cli dump range", cli([str(path), "--dump", "Notes", "--range", "A2"])[1], head + "\nA2\ts\tHeight measured\\tby interviewer\tGeneral\n")
        expect("cli grep", cli([str(path), "--grep", "wo", "--sheet", "Table 1"])[1], head + "\nTable 1\tA3\ts\tWomen\tGeneral\thidden-row\n")
        code, out, err = cli([str(path), "--dump", "Nope"])
        expect("cli refusal", (code, out, err.startswith("xlsx-cells: ERROR: book.xlsx: no sheet 'Nope'")), (2, "", True))
        expect("cli one ref", cli([str(path), "--cells", "Table 1"])[0], 2)
        expect("cli mean without cells", cli([str(path), "--sheets", "--mean"])[0], 2)
        expect("cli no mode", cli([str(path)])[0], 2)
        expect("cli missing file", cli([str(Path(d) / "absent.xlsx"), "--sheets"])[0], 2)

    for f in failures:
        print(f"check: FAIL {f}", file=sys.stderr)
    print("check: FAILED" if failures else "check: OK")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
