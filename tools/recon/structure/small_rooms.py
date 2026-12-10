"""The smallest room a room-segmentation step separates from the room its door
opens into: a sweep over synthetic two-room plans (a WC or en-suite beside a
corridor or a larger room), by the door's clear width, the small room's width
and depth, and the neighbour's size.

    python -I tools/recon/structure/small_rooms.py --bin VIGIL_RECON_ROOMS --name STEP --out DIR [--bin-args "..."]

Each plan is drawn on a grid at RES (0.04 m, the product's occupancy:
SlamConfig::default().map_res_m) [D]:
- the neighbour, NW x NH of free floor (one of NEIGHBOURS) [D];
- to its right, across an interior wall INNER_WALL thick [D], the small room:
  WIDTH along that wall, DEPTH away from it, both interior (wall face to wall
  face), its top aligned with the neighbour's;
- one door through that wall, of clear width DOOR, centred on the span the
  two rooms share;
- for "in a flat" only: to the neighbour's left, across another interior
  wall, a 4.0 x 3.6 m room behind a BEYOND_DOOR door (a hall leading on) [D];
- an outer wall OUTER_WALL thick around all of it; the rest unknown.
Pixels: free 255, occupied 0, unknown 205, read by vigil_recon_rooms' own
mapping (S1's: free >= 250, occupied <= its --occupied-max); the plan
rotation is estimated by the step as in S1 (on these axis-aligned plans the
product's dominant_direction returns its bin centre, 0.25 deg).

The step's labels (16-bit PGM, 0 = no room) decide each plan's outcome:
- "separate": the small room's majority label is a room, not the
  neighbour's majority label, and covers at least half of the small room;
- "merged": the small room's majority label is the neighbour's (or the room beyond's);
- "unlabelled": the small room's majority label is 0 (no room);
- "other": a room label covering less than half of the small room.
Written to DIR: every plan and its labels, and DIR/sweep.json (the step's
binary and its sha256, every plan's outcome, and per neighbour, door width
and depth: the smallest width that separates, and the smallest from which
every wider plan in the sweep separates).
"""

from __future__ import annotations

import argparse
import hashlib
import json
import shlex
import subprocess
import sys
from pathlib import Path

import numpy as np

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import pnm  # noqa: E402

RES = 0.04  # the product's occupancy resolution
# [D] (name, width across, length along the shared wall, the room beyond the neighbour or None):
# the isolated pairs are the worst case; "corridor in a flat" opens, through a second door, onto a
# larger room beyond, as a hall does.
NEIGHBOURS = (("corridor 1.1 x 4.0 m", 1.1, 4.0, None), ("room 2.0 x 2.0 m", 2.0, 2.0, None),
              ("room 3.0 x 3.0 m", 3.0, 3.0, None), ("room 4.0 x 3.6 m", 4.0, 3.6, None),
              ("corridor 1.1 x 4.0 m in a flat", 1.1, 4.0, (4.0, 3.6)))
BEYOND_DOOR = 0.80  # [D] the clear width of the door from the neighbour to the room beyond
INNER_WALL, OUTER_WALL = 0.12, 0.20  # [D]
MARGIN = 0.40  # [D] unknown around the outer wall
DOORS = (0.75, 0.80, 0.85, 0.90)  # clear widths
DEPTHS = (1.0, 1.2, 1.5, 2.0, 2.5)  # [D]
WIDTHS = tuple(round(0.8 + 0.1 * i, 2) for i in range(19))  # 0.8 .. 2.6 m [D]
FREE, OCC, UNKNOWN = 255, 0, 205


def px(m: float) -> int:
    return int(round(m / RES))


def plan(nw: float, nh: float, width: float, depth: float, door: float, beyond: tuple[float, float] | None = None):
    """(map, neighbour mask, small-room mask, beyond-room mask or None), or None if a door does not fit
    the span the rooms it joins share. Left to right: [the room beyond], the neighbour, the small room."""
    m, ow, iw = px(MARGIN), px(OUTER_WALL), px(INNER_WALL)
    lw, ld, sw, sd, dw = px(nw), px(nh), px(width), px(depth), px(door)
    bw, bh = (px(beyond[0]), px(beyond[1])) if beyond else (0, 0)
    shared = min(ld, sw)
    if shared < dw + 2 or (beyond and min(ld, bh) < px(BEYOND_DOOR) + 2):  # a jamb cell each side at least
        return None
    rows = max(ld, sw, bh)
    x_n = (bw + iw) if beyond else 0  # the neighbour's left edge, from the interior's left
    h = 2 * m + 2 * ow + rows
    w = 2 * m + 2 * ow + x_n + lw + iw + sd
    img = np.full((h, w), UNKNOWN, np.uint8)
    top, left = m + ow, m + ow
    img[top - ow:top + rows + ow, left - ow:left + x_n + lw + iw + sd + ow] = OCC
    large, small = np.zeros_like(img, bool), np.zeros_like(img, bool)
    large[top:top + ld, left + x_n:left + x_n + lw] = True
    small[top:top + sw, left + x_n + lw + iw:left + x_n + lw + iw + sd] = True
    img[large | small] = FREE
    d0 = top + (shared - dw) // 2
    img[d0:d0 + dw, left + x_n + lw:left + x_n + lw + iw] = FREE
    far = None
    if beyond:
        far = np.zeros_like(img, bool)
        far[top:top + bh, left:left + bw] = True
        img[far] = FREE
        bd = px(BEYOND_DOOR)
        b0 = top + (min(ld, bh) - bd) // 2
        img[b0:b0 + bd, left + bw:left + bw + iw] = FREE
    return img, large, small, far


def outcome(labels: np.ndarray, large: np.ndarray, small: np.ndarray, far: np.ndarray | None = None) -> dict:
    def majority(mask):
        vals, counts = np.unique(labels[mask], return_counts=True)
        k = int(np.argmax(counts))
        return int(vals[k]), float(counts[k] / mask.sum())

    lab_s, share_s = majority(small)
    lab_l, _ = majority(large)
    lab_f = majority(far)[0] if far is not None else None
    if lab_s == 0:
        kind = "unlabelled"
    elif lab_s in (lab_l, lab_f):
        kind = "merged"
    elif share_s >= 0.5:
        kind = "separate"
    else:
        kind = "other"
    out = {"outcome": kind, "smallLabel": lab_s, "smallShare": share_s, "neighbourLabel": lab_l}
    if far is not None:
        out["beyondLabel"] = lab_f
    return out


def summary(results: list[dict]) -> dict:
    out = {}
    for name, _, _, _ in NEIGHBOURS:
        for door in DOORS:
            for depth in DEPTHS:
                rs = sorted((r for r in results if r["neighbour"] == name and r["door"] == door and r["depth"] == depth), key=lambda r: r["width"])
                sep = [r["width"] for r in rs if r["outcome"] == "separate"]
                from_on = next((r["width"] for i, r in enumerate(rs) if all(q["outcome"] == "separate" for q in rs[i:])), None)
                out[f"{name}; door {door:.2f} m; depth {depth:.1f} m"] = {
                    "neighbour": name, "door": door, "depth": depth, "smallestSeparated": sep[0] if sep else None,
                    "separatedFromWidthOn": from_on, "widthsTried": [r["width"] for r in rs],
                    "outcomes": {o: sum(1 for r in rs if r["outcome"] == o) for o in ("separate", "merged", "unlabelled", "other", "error")}}
    return out


def sha256(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--bin", type=Path, required=True)
    ap.add_argument("--name", required=True)
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--bin-args", default="", help="extra arguments for the step's binary, e.g. --occupied-max 89")
    a = ap.parse_args(argv)
    if a.out.exists():
        raise SystemExit(f"{a.out} exists; give a new directory")
    (a.out / "plans").mkdir(parents=True)
    results = []
    for name, nw, nh, beyond in NEIGHBOURS:
        for door in DOORS:
            for depth in DEPTHS:
                for width in WIDTHS:
                    drawn = plan(nw, nh, width, depth, door, beyond)
                    if drawn is None:
                        continue
                    img, large, small, far = drawn
                    stem = f"{name.split()[0]}{nw:.1f}x{nh:.1f}{'_flat' if beyond else ''}_door{door:.2f}_depth{depth:.1f}_width{width:.1f}"
                    mp, lp, jp = (a.out / "plans" / f"{stem}{s}" for s in (".pgm", "_labels.pgm", ".json"))
                    pnm.write(mp, img)
                    cmd = [str(a.bin), "--map", str(mp), "--res", str(RES), "--labels", str(lp), "--json", str(jp)] + shlex.split(a.bin_args)
                    p = subprocess.run(cmd, capture_output=True, text=True)
                    r = {"neighbour": name, "door": door, "depth": depth, "width": width, "plan": mp.name, "exit": p.returncode}
                    if p.returncode != 0:
                        r.update(outcome="error", stderr=p.stderr.strip()[-400:])
                    else:
                        r.update(outcome(pnm.read(lp), large, small, far))
                    results.append(r)
    doc = {"step": a.name, "bin": str(a.bin), "binSha256": sha256(a.bin), "binArgs": a.bin_args, "resM": RES,
           "neighbours": [list(n) for n in NEIGHBOURS], "beyondDoorM": BEYOND_DOOR, "innerWallM": INNER_WALL, "outerWallM": OUTER_WALL,
           "summary": summary(results), "plans": results}
    (a.out / "sweep.json").write_text(json.dumps(doc, indent=1) + "\n")
    for k, v in doc["summary"].items():
        print(f"{a.name}: {k}: smallest separated {v['smallestSeparated']}, every width from {v['separatedFromWidthOn']}, {v['outcomes']}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
