"""Doors found, missed and false in CAREHOME's night-site C1 fixtures (#148):
each fixture's site_map.json (the product's site map, map frame, the dock
its origin) read against the night site's true doors (apartment frame).

  python -I c1_doors.py table --fixtures DIR --sums FILE [--out JSON]
      every file FILE lists (sha256sum format, paths relative to DIR) is
      checked first; then, per fixture directory DIR/<name> holding a
      site_map.json and a regions.json: the site map's doors in the apartment
      frame (through regions.json's dock pose, the map origin), each matched
      to the nearest true door within MATCH_M, the rest false; true doors no
      site-map door matched are missed.
  python -I c1_doors.py held --fixtures DIR --sums FILE --bin VIGIL_RECON_ROOMS --out DIR
      the structure step of VIGIL_RECON_ROOMS on each fixture's final map alone: the site
      map's occupancy grid as an 8-bit PGM (free 255, occupied 0, unknown
      128; image row 0 the grid's top row), vigil_recon_rooms on it with
      --origin at the cell the run's room step starts from (the dock, the map
      origin, or the first free cell within 3 of it, as structure.rs
      searches), and its doors (doorList) back in the apartment frame. In the
      held step (impl-02) the rooms and OPEN doors come from the occupancy alone (the LiDAR points
      only place a door on its wall line); CLOSED doors need the run's LiDAR
      points and the poses they were seen from, which the fixtures do not
      hold (vigil_recon_rooms's only points are the occupied cell centres),
      so they are listed apart and not scored.
  python -I c1_doors.py --self-test

The true doors (apartment frame, wall centre lines, m), from CAREHOME's
layout (code/target-carehome/r2-replan/code/crates/vigil-world/src/apartment.rs,
read, not built) and RECON-EVAL's relay of CAREHOME's figures:
- living: w-bed-east (x 4.5), y 0.5-1.4 (opening "door-living", offset 0.5, 0.9 m);
- entry: w-east (x 8.5), y 0.6-1.6 ("door-entry", offset 0.6, 1.0 m);
- en-suite: w-bed-east (x 4.5), centre y about 4.01 (CAREHOME's figure,
  "door-bath", 0.85 m);
- patio (C1 layouts only): w-west (x 0.0), y 0.40-1.30 (n13::C1_Y_M), its
  leaf closed in every fixture here.
A fixture directory named B... has B's layout (no patio door), C1... C1's.
MATCH_M [D]: 0.30 m, under half the narrowest true door (0.85 m), so a
match is the same opening and two openings are never one match.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import math
import subprocess
import sys
from pathlib import Path

MATCH_M = 0.30

TRUE_DOORS = {
    "living": (4.5, 0.95),
    "entry": (8.5, 1.1),
    "en-suite": (4.5, 4.01),
    "patio": (0.0, 0.85),
}


def true_doors(name: str) -> dict[str, tuple[float, float]]:
    if name.startswith("C1"):
        return dict(TRUE_DOORS)
    if name.startswith("B"):
        return {k: v for k, v in TRUE_DOORS.items() if k != "patio"}
    raise ValueError(f"fixture {name!r}: neither a B nor a C1 layout")


def to_apartment(dock: list[float], p: list[float]) -> tuple[float, float]:
    """A map-frame point in the apartment frame (the map origin is the dock pose x, y, heading)."""
    x, y, th = dock
    c, s = math.cos(th), math.sin(th)
    return (x + c * p[0] - s * p[1], y + s * p[0] + c * p[1])


def classify(doors: list[dict], truth: dict[str, tuple[float, float]]) -> dict:
    """Greedy nearest-first matching of site-map doors (apartment-frame `centre`) to true doors."""
    pairs = sorted(
        (math.dist(d["centre"], t), i, k) for i, d in enumerate(doors) for k, t in truth.items()
    )
    used_d, used_t, found = set(), set(), {}
    for dist, i, k in pairs:
        if dist > MATCH_M or i in used_d or k in used_t:
            continue
        used_d.add(i)
        used_t.add(k)
        found[k] = dict(doors[i], offM=round(dist, 3))
    return {
        "found": found,
        "missed": sorted(k for k in truth if k not in used_t),
        "false": [doors[i] for i in range(len(doors)) if i not in used_d],
    }


def fixture(dirpath: Path) -> dict:
    sm = json.loads((dirpath / "site_map.json").read_text())
    rg = json.loads((dirpath / "regions.json").read_text())
    doors = []
    for d in sm["doors"]:
        a = to_apartment(rg["dock"], d["centre"])
        doors.append({
            "centre": [round(a[0], 3), round(a[1], 3)],
            "widthM": round(d["opening"]["widthM"], 3),
            "state": d["state"],
            "connects": d["connects"],
        })
    out = classify(doors, true_doors(dirpath.name))
    out["run"] = rg.get("run")
    out["seed"] = rg.get("seed")
    return out


def decode_cells(grid: dict) -> list[str]:
    """The site map's occupancy runs (`<state><count>`, comma-separated, row-major from the origin cell)."""
    out: list[str] = []
    for run in grid["cells"].split(",") if grid["cells"] else []:
        state, n = run[0], int(run[1:])
        if state not in "ufo":
            raise ValueError(f"occupancy run {run!r}: state u, f or o")
        out.extend(state * n)
    if len(out) != grid["w"] * grid["h"]:
        raise ValueError(f"runs cover {len(out)} cells, the grid has {grid['w'] * grid['h']}")
    return out


def grid_pgm(grid: dict) -> bytes:
    """The grid as an 8-bit PGM, image row v the grid's row h - 1 - v (vigil_recon_rooms's mapping)."""
    w, h = grid["w"], grid["h"]
    cells = decode_cells(grid)
    grey = {"f": 255, "o": 0, "u": 128}
    rows = [bytes(grey[cells[(h - 1 - v) * w + u]] for u in range(w)) for v in range(h)]
    return b"P5\n%d %d\n255\n" % (w, h) + b"".join(rows)


def start_pixel(grid: dict) -> tuple[int, int]:
    """The image pixel (u, v) of the cell the room step starts from: the map origin's
    cell, else the first free cell within 3 of it in structure.rs's search order."""
    w, h, res = grid["w"], grid["h"], grid["res"]
    cells = decode_cells(grid)
    sx, sy = math.floor(-grid["origin"][0] / res), math.floor(-grid["origin"][1] / res)
    for d in range(4):
        for dx in range(-d, d + 1):
            for dy in range(-d, d + 1):
                x, y = sx + dx, sy + dy
                if 0 <= x < w and 0 <= y < h and cells[y * w + x] == "f":
                    return x, h - 1 - y
    raise ValueError("no free cell within 3 of the map origin")


def image_to_map(grid: dict, p: list[float]) -> tuple[float, float]:
    """vigil_recon_rooms's image coordinates (x right, y down from the top edge) in the site map's frame."""
    res, h = grid["res"], grid["h"]
    return (grid["origin"][0] + p[0] * res, grid["origin"][1] + (h - p[1]) * res)


def cmd_held(a) -> int:
    root, sums, out = Path(a.fixtures), Path(a.sums), Path(a.out)
    checked = check_sums(root, sums)
    out.mkdir(parents=True, exist_ok=True)
    names = sorted({rel.split("/")[0] for rel in checked})
    rows = {}
    for n in names:
        sm = json.loads((root / n / "site_map.json").read_text())
        rg = json.loads((root / n / "regions.json").read_text())
        grid = sm["occupancy"]
        pgm, js, lab = out / f"{n}.pgm", out / f"{n}.json", out / f"{n}.labels.pgm"
        pgm.write_bytes(grid_pgm(grid))
        u, v = start_pixel(grid)
        cmd = [a.bin, "--map", str(pgm), "--res", str(grid["res"]), "--labels", str(lab), "--json", str(js), "--origin", f"{u},{v}"]
        r = subprocess.run(cmd, capture_output=True, text=True)
        if r.returncode != 0:
            raise SystemExit(f"{n}: {' '.join(cmd)} exited {r.returncode}: {r.stderr.strip()}")
        rep = json.loads(js.read_text())
        doors, closed = [], []
        for d in rep["doorList"]:
            a_ = to_apartment(rg["dock"], list(image_to_map(grid, d["centreImage"])))
            rec = {"centre": [round(a_[0], 3), round(a_[1], 3)], "widthM": round(d["widthM"], 3),
                   "state": "Closed" if d["closed"] else "Open", "connects": [f"room-{k + 1}" for k in d["rooms"]]}
            (closed if d["closed"] else doors).append(rec)
        truth = {k: t for k, t in true_doors(n).items() if k in ("living", "en-suite")}
        row = classify(doors, truth)
        row.update(closedNotScored=closed, rooms=len(rep["rooms"]), startPixel=[u, v], cmd=cmd,
                   pgmSha256=hashlib.sha256(pgm.read_bytes()).hexdigest())
        rows[n] = row
        fd = ", ".join(f"{k} {v_['widthM']:.2f} m" for k, v_ in sorted(row["found"].items()))
        fl = "; ".join(f"({d['centre'][0]:.2f}, {d['centre'][1]:.2f}) {d['widthM']:.2f} m {d['connects']}" for d in row["false"])
        print(f"{n}: {row['rooms']} rooms; open doors found [{fd}]; missed {row['missed'] or 'none'}; false {fl or 'none'}; "
              f"{len(closed)} closed (not scored)")
    (out / "held.json").write_text(json.dumps({
        "bin": a.bin, "binSha256": hashlib.sha256(Path(a.bin).read_bytes()).hexdigest(), "matchM": MATCH_M,
        "scored": "open doors only: living and en-suite (the entry door and the patio leaf are closed in every run)",
        "sha256": checked, "fixtures": rows}, indent=1))
    return 0


def check_sums(root: Path, sums: Path) -> dict[str, str]:
    seen = {}
    for line in sums.read_text().splitlines():
        if not line.strip():
            continue
        want, rel = line.split(None, 1)
        rel = rel.strip()
        got = hashlib.sha256((root / rel).read_bytes()).hexdigest()
        if got != want:
            raise SystemExit(f"{rel}: sha256 {got}, expected {want}")
        seen[rel] = got
    return seen


def cmd_table(a) -> int:
    root, sums = Path(a.fixtures), Path(a.sums)
    checked = check_sums(root, sums)
    names = sorted({rel.split("/")[0] for rel in checked})
    rows = {}
    for n in names:
        if not all(f"{n}/{f}" in checked for f in ("site_map.json", "regions.json")):
            raise SystemExit(f"{n}: site_map.json and regions.json must both be in {sums}")
        rows[n] = fixture(root / n)
        r = rows[n]
        fd = ", ".join(f"{k} {v['state']} {v['widthM']:.2f} m" for k, v in sorted(r["found"].items()))
        fl = "; ".join(f"({d['centre'][0]:.2f}, {d['centre'][1]:.2f}) {d['widthM']:.2f} m {d['state']} {d['connects']}" for d in r["false"])
        print(f"{n}: found [{fd}]; missed {r['missed'] or 'none'}; false {fl or 'none'}")
    if a.out:
        Path(a.out).write_text(json.dumps({"matchM": MATCH_M, "trueDoors": TRUE_DOORS, "sha256": checked, "fixtures": rows}, indent=1))
    return 0


def self_test() -> int:
    # The map frame turned a quarter turn at the dock (0.45, 1.70): CAREHOME's door-1, map (-0.72, -4.09),
    # is the living-room door at about (4.54, 0.98).
    p = to_apartment([0.45, 1.70, math.pi / 2], [-0.7202504, -4.0945163])
    assert abs(p[0] - 4.5445) < 1e-3 and abs(p[1] - 0.9797) < 1e-3, p
    truth = true_doors("C1--x")
    assert set(truth) == {"living", "entry", "en-suite", "patio"} and "patio" not in true_doors("B--seed-2")
    doors = [
        {"centre": [4.55, 0.97], "state": "Open"},
        {"centre": [4.62, 0.80], "state": "Open"},  # a second, farther candidate for the same door: false
        {"centre": [7.18, 2.87], "state": "Closed"},
        {"centre": [8.57, 1.17], "state": "Closed"},
    ]
    r = classify(doors, truth)
    assert set(r["found"]) == {"living", "entry"}, r
    assert r["found"]["living"]["centre"] == [4.55, 0.97]
    assert r["missed"] == ["en-suite", "patio"], r
    assert [d["centre"] for d in r["false"]] == [[4.62, 0.80], [7.18, 2.87]], r
    try:
        true_doors("A--seed-1")
    except ValueError:
        pass
    else:
        raise AssertionError("an unknown layout was accepted")
    # A 3 x 2 grid from (-0.04, -0.04): row 0 (bottom) u f o, row 1 (top) f f u. The origin's
    # cell (1, 1) is free; the image's top row is the grid's top row.
    g = {"origin": [-0.04, -0.04], "res": 0.04, "w": 3, "h": 2, "cells": "u1,f1,o1,f2,u1"}
    assert decode_cells(g) == list("ufoffu")
    assert grid_pgm(g).endswith(bytes([255, 255, 128, 128, 255, 0])), grid_pgm(g)
    assert start_pixel(g) == (1, 0)
    # The origin's cell occupied: the first free cell within 3 in the search order (dx, then dy).
    g2 = dict(g, cells="u1,f1,o1,f1,o1,u1")
    assert start_pixel(g2) == (0, 0), start_pixel(g2)
    x, y = image_to_map(g, [1.5, 0.5])  # the centre of the top row's middle pixel
    assert abs(x - 0.02) < 1e-9 and abs(y - 0.02) < 1e-9, (x, y)
    for bad in ({**g, "cells": "u1,f1"}, {**g, "cells": "x6"}):
        try:
            decode_cells(bad)
        except ValueError:
            continue
        raise AssertionError(f"bad runs accepted: {bad['cells']}")
    print("c1_doors self-test ok")
    return 0


def main(argv=None) -> int:
    argv = sys.argv[1:] if argv is None else argv
    if argv == ["--self-test"]:
        return self_test()
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    t = sub.add_parser("table")
    t.add_argument("--fixtures", required=True)
    t.add_argument("--sums", required=True)
    t.add_argument("--out", default=None)
    hd = sub.add_parser("held")
    hd.add_argument("--fixtures", required=True)
    hd.add_argument("--sums", required=True)
    hd.add_argument("--bin", required=True, help="a vigil_recon_rooms build (the recorded run: the held step, bin-patch02)")
    hd.add_argument("--out", required=True, help="a directory for the PGMs, the bin's JSON and held.json")
    a = ap.parse_args(argv)
    return {"table": cmd_table, "held": cmd_held}[a.cmd](a)


if __name__ == "__main__":
    sys.exit(main())
