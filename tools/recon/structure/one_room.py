"""Amendment 4's ARKitScenes check: one room in, one room out, on the robot rig's LiDAR occupancy
of every kept ARKitScenes Validation scan (Amendment 2, A2.1; docs/results/recon_eval_preregistration.md,
Amendment 4: "ARKitScenes, per scan: one room in, one room out. Reported as the share of scans that
come out as exactly one room, and as the precision and recall against the scan's free floor taken
as a single room").

  python -I one_room.py starts --scans-file FILE --run-template ".../{scan}/robot/run" \\
          --path-template ".../{scan}/path.json" --out DIR
      per scan, DIR/<scan>.json in dock.json's form (startPixel, originPixel, the grid): the
      robot's start, path.json's first pose, as a pixel of the run's ours_occupancy.pgm, after
      checking that the PGM is the run's sitemap occupancy grid pixel for pixel. DIR/names.txt
      lists the scans with a start; DIR/refused.json names the others and why.
  python -I ipa_rooms.py ours --map-template ".../{name}/robot/run/ours_occupancy.pgm" --res 0.04 \\
          --origin-rule dock --dock-template "DIR/{name}.json" --names-file DIR/names.txt ...
      a room step on each map, started at the robot's start (passed as --origin U,V)
  python -I one_room.py score --scans-file FILE --run-template ... --set NAME=OUT ... --out FILE.json
      per scan and step: the rooms out (the step's own published count, and ipa's segments of
      more than 100 px), and ipa's precision and recall against the free floor as one room

Fixed before any scoring [D]:
- the map: the run's own ours_occupancy.pgm (255 free, 0 occupied, 160 unknown) at the sitemap
  grid's resolution (0.04 m), read by the step through S1's pre-registered mapping;
- where the step starts: the robot's start, the rig path's first pose (render_rig.py: the
  waypoint nearest the largest free region's centroid). Its grid cell, else the first free cell
  within 3 cells in structure.rs's search order (segment_rooms: rings d = 0..3, dx then dy, in
  the grid's x right / y up), the same search as the sim apartments' dock.json startPixel;
- the free floor taken as a single room: every free pixel of the map is one ground-truth room,
  whatever its connectivity (ipa's flood fill would split disconnected floor into rooms);
- "exactly one room out": the step's own published room count (its JSON's rooms) is 1. ipa's
  segment count (labels of more than 100 px) is reported beside.
"""
from __future__ import annotations

import argparse
import json
import math
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import numpy as np  # noqa: E402

import ipa_maps  # noqa: E402
import ipa_rooms  # noqa: E402
import pnm  # noqa: E402

GREY = {"f": 255, "o": 0, "u": 160}  # vigil_mapping_lab::run::occupancy_pgm
SEARCH_CELLS = 3  # structure.rs segment_rooms: the start's free cell within 3 cells


def decode_cells(grid: dict) -> np.ndarray:
    """The sitemap OccupancyGrid's runs (`<state><count>`, row-major from the origin cell, y up) as
    an (h, w) array of 'u' / 'f' / 'o'."""
    out: list[str] = []
    for run in grid["cells"].split(",") if grid["cells"] else []:
        if run[:1] not in ("u", "f", "o") or not run[1:].isdigit():
            raise ValueError(f"occupancy run {run!r}")
        out.extend(run[0] * int(run[1:]))
    if len(out) != grid["w"] * grid["h"]:
        raise ValueError(f"runs cover {len(out)} cells, the grid has {grid['w'] * grid['h']}")
    return np.array(out).reshape(grid["h"], grid["w"])


def grid_image(grid: dict) -> np.ndarray:
    """The grid as occupancy_pgm writes it: image row v is grid row h - 1 - v."""
    cells = decode_cells(grid)
    img = np.zeros(cells.shape, np.uint8)
    for k, g in GREY.items():
        img[cells == k] = g
    return img[::-1]


def start_record(grid: dict, pose: list) -> dict:
    """The robot's start (x, y in the map frame) as dock.json's record: its cell, and the first free
    cell within SEARCH_CELLS in structure.rs's order, as image pixels (u right, v down)."""
    w, h, res = grid["w"], grid["h"], grid["res"]
    cells = decode_cells(grid)
    sx, sy = math.floor((pose[0] - grid["origin"][0]) / res), math.floor((pose[1] - grid["origin"][1]) / res)
    inside = 0 <= sx < w and 0 <= sy < h
    start = None
    # structure.rs searches only when the start lies in the raster (`if let Some(..) = r.cell_of(start)`).
    for d in range(SEARCH_CELLS + 1 if inside else 0):
        for dx in range(-d, d + 1):
            for dy in range(-d, d + 1):
                x, y = sx + dx, sy + dy
                if start is None and 0 <= x < w and 0 <= y < h and cells[y, x] == "f":
                    start = [x, h - 1 - y]
    origin = [sx, h - 1 - sy] if inside else None
    return {"originPixel": origin, "originCellState": {"f": "free", "o": "occupied", "u": "unknown"}.get(cells[sy, sx]) if inside else None,
            "startPixel": start, "startIsOrigin": start is not None and start == origin, "pose": list(pose[:3]),
            "grid": {"origin": grid["origin"], "res": res, "w": w, "h": h}}


def cmd_starts(a) -> int:
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    names, refused = [], {}
    for scan in ipa_maps.names(a.scans_file):
        run = Path(a.run_template.format(scan=scan))
        grid = json.loads((run / "ours_sitemap.json").read_text())["occupancy"]
        pgm = pnm.read(run / "ours_occupancy.pgm")
        if pgm.shape != (grid["h"], grid["w"]) or not np.array_equal(pgm, grid_image(grid)):
            refused[scan] = "ours_occupancy.pgm is not the sitemap's occupancy grid"
            continue
        if abs(grid["res"] - a.res) > 1e-6:
            refused[scan] = f"the grid's resolution is {grid['res']} m, not {a.res} m"
            continue
        pose = json.loads(Path(a.path_template.format(scan=scan)).read_text())["poses"][0]
        rec = start_record(grid, pose)
        rec.update({"pgmIsSitemapGrid": True, "pgmSha256": ipa_rooms.sha256(run / "ours_occupancy.pgm")})
        (out / f"{scan}.json").write_text(json.dumps(rec, indent=1))
        if rec["originPixel"] is None:
            refused[scan] = "the robot's start lies outside the map"
        elif rec["startPixel"] is None:
            refused[scan] = f"no free cell within {SEARCH_CELLS} cells of the robot's start"
        else:
            names.append(scan)
    (out / "names.txt").write_text("".join(f"{n}\n" for n in names))
    (out / "refused.json").write_text(json.dumps(refused, indent=1))
    print(json.dumps({"scans": len(names) + len(refused), "with_start": len(names), "refused": refused}))
    return 0


def score_scan(grey: np.ndarray, labels: np.ndarray, rooms_out: int) -> dict:
    """ipa's precision and recall with the free floor as the one ground-truth room."""
    gt_ids = np.where(np.asarray(grey) >= ipa_maps.FREE_MIN, 0, -1)
    r = ipa_rooms.score_map(gt_ids, labels)
    r.update({"rooms_out": rooms_out, "one_room": rooms_out == 1, "free_px": int((gt_ids == 0).sum())})
    return r


def tally(counts: dict) -> dict:
    """Scans by room count (0, 1, 2, 3+), and the share with exactly one."""
    by = {"0": 0, "1": 0, "2": 0, "3+": 0}
    for c in counts.values():
        by[str(c) if c < 3 else "3+"] += 1
    n = len(counts)
    return {"scans": n, "exactly_one_room": by["1"], "exactly_one_room_share": by["1"] / n if n else None, "rooms_out": by,
            "not_one_room": sorted(s for s, c in counts.items() if c != 1)}


def summary(rows: dict) -> dict:
    out = tally({s: r["rooms_out"] for s, r in rows.items()})
    out["one_segment_over_100px_share"] = sum(r["segments"] == 1 for r in rows.values()) / len(rows) if rows else None
    out["means"] = ipa_rooms.means(rows, list(rows))
    return out


def cmd_score(a) -> int:
    scans = ipa_maps.names(a.scans_file)
    sets = dict(s.split("=", 1) for s in a.set)
    out = {"internal": True, "label": a.label, "rule": __doc__.split("Fixed before any scoring [D]:")[1].strip(),
           "notes": a.note, "scans": scans, "sets": {}, "summary": {}, "inputs": {}}
    runs_of = {scan: Path(a.run_template.format(scan=scan)) for scan in scans}
    # Beside, ungated: the room count the rig run's own product published (its step, at its map origin).
    product = {scan: json.loads((runs_of[scan] / "ours_run.json").read_text())["rooms"] for scan in scans}
    out["product_run"] = tally(product)
    out["maps"] = {scan: ipa_rooms.sha256(runs_of[scan] / "ours_occupancy.pgm") for scan in scans}
    for name, d in sets.items():
        d = Path(d)
        runs = json.loads((d / "runs.json").read_text())
        rows = {}
        for scan in scans:
            cmd = runs["runs"][scan]["cmd"]
            rep = json.loads((d / "json" / f"{scan}.json").read_text())
            r = score_scan(pnm.read(runs_of[scan] / "ours_occupancy.pgm"), pnm.read(d / "labels" / f"{scan}.pgm"), len(rep["rooms"]))
            r.update({"origin": cmd[cmd.index("--origin") + 1] if "--origin" in cmd else "s1", "product_run_rooms": product[scan],
                      "map_sha256": rep.get("sha256")})
            if r["map_sha256"] != out["maps"][scan]:
                raise SystemExit(f"{name} {scan}: the step read a map of sha256 {r['map_sha256']}, not the run's {out['maps'][scan]}")
            rows[scan] = r
        out["sets"][name] = rows
        out["summary"][name] = summary(rows)
        out["inputs"][name] = {"dir": str(d), "bin_sha256": runs["bin_sha256"], "runs_json_sha256": ipa_rooms.sha256(d / "runs.json")}
    Path(a.out).write_text(json.dumps(out, indent=1))
    print(json.dumps({k: {kk: v[kk] for kk in ("scans", "exactly_one_room", "exactly_one_room_share", "rooms_out")} for k, v in out["summary"].items()}))
    return 0


def main(argv=None) -> int:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = p.add_subparsers(dest="cmd", required=True)
    s = sub.add_parser("starts")
    s.add_argument("--scans-file", required=True)
    s.add_argument("--run-template", required=True, help="each scan's robot-rig run directory, with {scan}")
    s.add_argument("--path-template", required=True, help="each scan's rig path.json, with {scan}")
    s.add_argument("--res", type=float, default=0.04, help="the resolution the steps are given (--res); a grid at another is refused")
    s.add_argument("--out", required=True)
    c = sub.add_parser("score")
    c.add_argument("--scans-file", required=True)
    c.add_argument("--run-template", required=True)
    c.add_argument("--set", action="append", required=True, help="NAME=DIR of an `ipa_rooms.py ours` run")
    c.add_argument("--label", default="")
    c.add_argument("--note", action="append", default=[])
    c.add_argument("--out", required=True)
    a = p.parse_args(argv)
    return {"starts": cmd_starts, "score": cmd_score}[a.cmd](a)


if __name__ == "__main__":
    raise SystemExit(main())
