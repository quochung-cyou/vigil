#!/usr/bin/env python3
"""
A bought board's edge from its vendor's Gerber (RS-274X) files, for placing its parts from
the published design files instead of guessing its outline.

  tools/cad/gerber_outline.py FILE [--layer "BOARD GEOMETRY/OUTLINE"] [--strokes]
        print, as JSON, the file's sha256 and the board edge (the layer's largest closed
        stroke: extents, size and centre in mm), with the whole layer's extents beside it

Cadence Allegro writes several layers into one art file and starts each with a comment
record "G04 Layer: <class>/<subclass>*"; only the named layer's draws and flashes count
(a title block or assembly drawing in the same file does not), and on that layer the board
edge is the largest closed loop (TI's outline layer also carries lettering and a title
box). Coordinates follow the file's
%FS…% format (leading-zero suppression, absolute) and %MO…% units; arcs (G02/G03, with
G75 multi-quadrant mode) count with their bulge, not only their end points.

Self-tests: tools/cad/test_gerber.py (run with tools/cad/build_cad.sh --self-test).
"""
from __future__ import annotations

import argparse
import hashlib
import json
import math
import re
import sys

_FS = re.compile(r"%FS([LT])([AI])X(\d)(\d)Y(\d)(\d)\*")
_MO = re.compile(r"[%*]MO(MM|IN)\*")  # its own block, or after FS in one (Allegro: %FSLAX25Y25*MOMM*%)
_LAYER = re.compile(r"G04 Layer:\s*(.+)$")
_COORD = re.compile(r"([XYIJ])([+-]?\d+)")


class GerberError(ValueError):
    pass


def _value(text: str, decimals: int, zeros: str, digits: int) -> float:
    sign = -1.0 if text.startswith("-") else 1.0
    t = text.lstrip("+-")
    if zeros == "T":  # trailing zeros omitted: pad on the right to the full width
        t = t.ljust(digits, "0")
    return sign * int(t) / 10**decimals


def _arc_points(sx, sy, ex, ey, cx, cy, clockwise: bool):
    """End points plus every axis extreme the arc passes (a full circle when start = end)."""
    r = math.hypot(sx - cx, sy - cy)
    a0 = math.atan2(sy - cy, sx - cx)
    a1 = math.atan2(ey - cy, ex - cx)
    sweep = (a0 - a1) if clockwise else (a1 - a0)
    sweep %= 2 * math.pi
    if sweep == 0:
        sweep = 2 * math.pi
    pts = [(sx, sy), (ex, ey)]
    for k in range(4):
        a = k * math.pi / 2
        d = ((a0 - a) if clockwise else (a - a0)) % (2 * math.pi)
        if d <= sweep:
            pts.append((cx + r * math.cos(a), cy + r * math.sin(a)))
    return pts


def layer_extents(text: str, layer: str) -> dict:
    """Extents (mm) of one layer's drawn path: {"x": [min, max], "y": [min, max], "points": n}."""
    pts = [p for s in layer_strokes(text, layer) for p in s]
    xs = [p[0] for p in pts]
    ys = [p[1] for p in pts]
    return {"x": [min(xs), max(xs)], "y": [min(ys), max(ys)], "points": len(pts)}


def board_edge(text: str, layer: str) -> dict:
    """The board edge: the layer's largest closed stroke (an outline layer may also carry lettering
    and a title box, which are smaller or open)."""
    loops = [stroke_box(s) for s in layer_strokes(text, layer)]
    loops = [b for b in loops if b["closed"]]
    if not loops:
        raise GerberError(f"layer {layer!r} has no closed stroke")
    return max(loops, key=lambda b: (b["x"][1] - b["x"][0]) * (b["y"][1] - b["y"][0]))


def stroke_box(stroke: list[tuple[float, float]]) -> dict:
    """A stroke's extents and whether it closes on itself (a loop such as a board edge)."""
    xs = [p[0] for p in stroke]
    ys = [p[1] for p in stroke]
    closed = len(stroke) > 2 and math.dist(stroke[0], stroke[-1]) < 1e-3
    return {"x": [min(xs), max(xs)], "y": [min(ys), max(ys)], "points": len(stroke), "closed": closed}


def layer_strokes(text: str, layer: str) -> list[list[tuple[float, float]]]:
    """The layer's drawn path as strokes (mm): each move (D02) starts one; a flash (D03) is its own."""
    fs = _FS.search(text)
    if not fs:
        raise GerberError("no %FS format statement")
    zeros, mode, xi, xd, yi, yd = fs.groups()
    if mode != "A":
        raise GerberError("incremental coordinates are not read")
    mo = _MO.search(text)
    if not mo:
        raise GerberError("no %MO units statement")
    scale = 1.0 if mo.group(1) == "MM" else 25.4
    xd, yd, xw, yw = int(xd), int(yd), int(xi) + int(xd), int(yi) + int(yd)
    current = None
    x = y = 0.0
    interp = "G01"
    multi = False
    seen_layer = False
    strokes: list[list[tuple[float, float]]] = []
    pts: list[tuple[float, float]] = []  # the stroke being drawn
    # Records end with '*'; parameter blocks (%…%) carry no draws.
    body = re.sub(r"%[^%]*%", "", text)
    for rec in body.replace("\n", "").replace("\r", "").split("*"):
        rec = rec.strip()
        if not rec:
            continue
        m = _LAYER.match(rec)
        if m:
            if pts:
                strokes.append(pts)
                pts = []
            current = m.group(1).strip()
            seen_layer = seen_layer or current == layer
            continue
        if rec.startswith("G04"):
            continue
        for g in re.findall(r"G0?([0-9]{1,2})", rec):
            g = int(g)
            if g in (1, 2, 3):
                interp = f"G0{g}"
            elif g == 75:
                multi = True
            elif g == 74:
                multi = False
        coords = dict((k, v) for k, v in _COORD.findall(rec))
        op = re.search(r"D0?([1-3])$", rec)
        if not coords and not op:
            continue
        nx = _value(coords["X"], xd, zeros, xw) * scale if "X" in coords else x
        ny = _value(coords["Y"], yd, zeros, yw) * scale if "Y" in coords else y
        d = int(op.group(1)) if op else 1  # a coordinate without D code repeats D01 (deprecated, still written)
        if current == layer:
            if d == 1:
                if not pts:
                    pts.append((x, y))
                if interp in ("G02", "G03"):
                    if not multi:
                        raise GerberError("single-quadrant arcs (G74) are not read")
                    ci = _value(coords.get("I", "0"), xd, zeros, xw) * scale
                    cj = _value(coords.get("J", "0"), yd, zeros, yw) * scale
                    bulge = _arc_points(x, y, nx, ny, x + ci, y + cj, interp == "G02")
                    pts.extend(bulge[2:])  # the arc's extremes, then its end point
                pts.append((nx, ny))
            else:
                if pts:
                    strokes.append(pts)
                    pts = []
                if d == 3:
                    strokes.append([(nx, ny)])
        x, y = nx, ny
    if pts:
        strokes.append(pts)
    if not seen_layer:
        raise GerberError(f"no layer {layer!r} in the file")
    if not strokes:
        raise GerberError(f"layer {layer!r} draws nothing")
    return strokes


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("file")
    ap.add_argument("--layer", default="BOARD GEOMETRY/OUTLINE")
    ap.add_argument("--strokes", action="store_true", help="also list each stroke's extents and whether it closes")
    a = ap.parse_args(argv)
    with open(a.file, "rb") as fh:
        raw = fh.read()
    text = raw.decode("latin-1")
    edge = board_edge(text, a.layer)
    out: dict = {
        "file": a.file.split("/")[-1],
        "sha256": hashlib.sha256(raw).hexdigest(),
        "layer": a.layer,
        "boardEdge": {
            "xMm": [round(v, 5) for v in edge["x"]],
            "yMm": [round(v, 5) for v in edge["y"]],
            "sizeMm": [round(edge["x"][1] - edge["x"][0], 5), round(edge["y"][1] - edge["y"][0], 5)],
            "centreMm": [round((edge["x"][0] + edge["x"][1]) / 2, 5), round((edge["y"][0] + edge["y"][1]) / 2, 5)],
        },
        "layerExtentsMm": {k: [round(v, 5) for v in layer_extents(text, a.layer)[k]] for k in "xy"},
    }
    if a.strokes:
        out["strokes"] = [
            {k: ([round(v, 5) for v in b[k]] if k in "xy" else b[k]) for k in b}
            for b in (stroke_box(s) for s in layer_strokes(text, a.layer))
        ]
    print(json.dumps(out, indent=1))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
