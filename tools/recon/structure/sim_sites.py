"""The product's own mapping runs on every simulated site, and their scores,
for one build of vigil-mapping-lab: the sim-site before/after table of a
structure-step change (docs/results/recon_eval_preregistration.md, S1).

  python -I sim_sites.py run     --bin-dir DIR --out DIR [--jobs N] [--sites a,b] [--record FILE]
      vigil_map_run --site S --out OUT/S for every site vigil_map_run --list names,
      N at a time (default 1, the group's host-load rule), each on one thread at
      nice 19; OUT/runs.json (or OUT/FILE, for a batch run in parts)
  python -I sim_sites.py rescore --bin-dir DIR --runs DIR --name FILE [--jobs N]
      vigil_map_rebuild --stored on each site the runs wrote: the run's own site map
      scored by this build's scorer (RUNS/S/FILE)
  python -I sim_sites.py table   --bin-dir DIR --runs DIR [--structure FILE] --out JSON
      vigil_map_scores over the runs (the run's structure.json, or FILE per site)
  python -I sim_sites.py gt      --bin-dir DIR --runs DIR [--checkout DIR]
      per site S the runs wrote (RUNS/S/map.pgm, RUNS/S/sitemap.json): the true
      site from vigil_map_truth (RUNS/S/truth.json; refused unless its
      layoutSha256 is the one the run's replay records), the check that
      map.pgm is the site map's occupancy grid (free 255, occupied 0, unknown
      160, image row 0 the grid's top row), then in map.pgm's own pixels:
      RUNS/S/gt_segmentation.pgm, ipa's ground-truth form as cubicasa.py draws
      it (black; each true room at its wall faces filled white, outlined
      black), and RUNS/S/dock.json, the map origin's pixel (U, V) (column, row
      from the top-left; the robot on its dock at the start) and the room
      step's start pixel (the first free cell within 3 of it, structure.rs's
      search), with the map → world transform used
  python -I sim_sites.py --self-test

Each run gets RAYON_NUM_THREADS=1 (vigil-optics renders depth with rayon) so
N runs use N threads. The binaries are named by their sha256 in runs.json:
a run from a directory outside a git checkout has no commit of its own
(vigil_mapping_lab::provenance), so the build's source is recorded beside it
(--source, free text).
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))  # c1_doors and pnm beside it (python -I drops the script directory)


def sha256(path: Path) -> str:
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()


def env_one_thread() -> dict:
    env = dict(os.environ)
    env.update(RAYON_NUM_THREADS="1", OMP_NUM_THREADS="1")
    return env


def run_cmd(bin_dir: Path, site: str, out: Path) -> list[str]:
    return ["nice", "-n", "19", str(bin_dir / "vigil_map_run"), "--site", site, "--out", str(out / site)]


def rescore_cmd(bin_dir: Path, site: str, runs: Path) -> list[str]:
    """vigil_map_rebuild --stored: its stdout is the bare StructureScore vigil_map_scores reads."""
    return ["nice", "-n", "19", str(bin_dir / "vigil_map_rebuild"), "--dir", str(runs / site), "--name", f"mapping_{site}",
            "--site", site, "--stored"]


def table_cmd(bin_dir: Path, runs: Path, structure: str | None, out: Path) -> list[str]:
    cmd = [str(bin_dir / "vigil_map_scores"), "--sites", str(runs)]
    if structure:
        cmd += ["--structure", structure]
    return cmd + ["--out", str(out)]


def sites(bin_dir: Path, only: str | None) -> list[str]:
    names = subprocess.run([str(bin_dir / "vigil_map_run"), "--list"], capture_output=True, text=True, check=True).stdout.split()
    if only:
        want = only.split(",")
        missing = [s for s in want if s not in names]
        if missing:
            raise SystemExit(f"unknown sites {missing}; vigil_map_run --list names {names}")
        names = [s for s in names if s in want]
    return names


def batch(cmds: dict[str, list[str]], logs: dict[str, Path], jobs: int, stdout: dict[str, Path] | None = None) -> dict:
    """Run each site's command (at most `jobs` at once): stderr to its log, and
    stdout too unless `stdout` names a file for it."""
    def one(site: str) -> tuple[str, dict]:
        logs[site].parent.mkdir(parents=True, exist_ok=True)
        t0 = time.monotonic()
        with open(logs[site], "w") as log:
            if stdout:
                with open(stdout[site], "w") as so:
                    r = subprocess.run(cmds[site], stdout=so, stderr=log, env=env_one_thread(), cwd="/")
            else:
                r = subprocess.run(cmds[site], stdout=log, stderr=subprocess.STDOUT, env=env_one_thread(), cwd="/")
        rec = {"cmd": cmds[site], "status": r.returncode, "wall_s": round(time.monotonic() - t0, 1), "log": str(logs[site])}
        print(f"{site}: exit {r.returncode} in {rec['wall_s']} s", flush=True)
        return site, rec

    with ThreadPoolExecutor(max_workers=max(1, jobs)) as ex:
        return dict(ex.map(one, list(cmds)))


def cmd_run(a) -> int:
    bin_dir, out = Path(a.bin_dir).resolve(), Path(a.out).resolve()
    names = sites(bin_dir, a.sites)
    cmds = {s: run_cmd(bin_dir, s, out) for s in names}
    recs = batch(cmds, {s: out / f"{s}.log" for s in names}, a.jobs)
    meta = {"bin": str(bin_dir / "vigil_map_run"), "bin_sha256": sha256(bin_dir / "vigil_map_run"), "source": a.source, "runs": recs}
    (out / record_name(a.record)).write_text(json.dumps(meta, indent=1))
    return 0 if all(r["status"] == 0 for r in recs.values()) else 1


def record_name(name: str) -> str:
    """The batch record's file name: a plain .json name in OUT, never a path."""
    if not name.endswith(".json") or Path(name).name != name or name.startswith("."):
        raise SystemExit(f"--record {name!r}: a file name ending .json, in OUT")
    return name


def cmd_rescore(a) -> int:
    bin_dir, runs = Path(a.bin_dir).resolve(), Path(a.runs).resolve()
    names = sorted(p.name for p in runs.iterdir() if (p / "sitemap.json").exists())
    cmds = {s: rescore_cmd(bin_dir, s, runs) for s in names}
    recs = batch(cmds, {s: runs / f"{s}.{a.name}.log" for s in names}, a.jobs, {s: runs / s / a.name for s in names})
    meta = {"bin": str(bin_dir / "vigil_map_rebuild"), "bin_sha256": sha256(bin_dir / "vigil_map_rebuild"), "source": a.source, "runs": recs}
    (runs / f"rescore-{a.name}.json").write_text(json.dumps(meta, indent=1))
    return 0 if all(r["status"] == 0 for r in recs.values()) else 1


PGM_GREY = {"f": 255, "o": 0, "u": 160}  # vigil_mapping_lab::run::occupancy_pgm


def grid_image(grid: dict) -> "np.ndarray":
    """The site map's occupancy grid as map.pgm draws it: image row v is grid row h - 1 - v."""
    import numpy as np

    import c1_doors

    w, h = grid["w"], grid["h"]
    cells = np.array([PGM_GREY[c] for c in c1_doors.decode_cells(grid)], dtype=np.uint8).reshape(h, w)
    return cells[::-1]


def to_pixel(grid: dict, p: list[float]) -> tuple[float, float]:
    """A map-frame point in image coordinates (x right, y down; pixel (u, v) spans [u, u + 1) × [v, v + 1))."""
    return ((p[0] - grid["origin"][0]) / grid["res"], grid["h"] - (p[1] - grid["origin"][1]) / grid["res"])


def gt_image(grid: dict, truth: dict) -> "np.ndarray":
    """Black, each true room at its faces filled white with a black outline (PIL, cubicasa.py's
    `dg.polygon(.., fill=255, outline=0)`); PIL puts integer coordinates on pixel centres, so
    image coordinates are shifted by half a pixel."""
    import numpy as np
    from PIL import Image, ImageDraw

    img = Image.new("L", (grid["w"], grid["h"]), 0)
    dg = ImageDraw.Draw(img)
    for r in truth["rooms"]:
        dg.polygon([(x - 0.5, y - 0.5) for x, y in (to_pixel(grid, p) for p in r["facesMap"])], fill=255, outline=0)
    return np.asarray(img)


def dock_record(grid: dict, truth: dict) -> dict:
    import c1_doors

    import math

    res, h, w = grid["res"], grid["h"], grid["w"]
    x, y = math.floor(-grid["origin"][0] / res), math.floor(-grid["origin"][1] / res)
    inside = 0 <= x < w and 0 <= y < h
    state = c1_doors.decode_cells(grid)[y * w + x] if inside else None
    u, v = c1_doors.start_pixel(grid)
    return {
        "originPixel": [x, h - 1 - y] if inside else None,
        "originCellState": {"f": "free", "o": "occupied", "u": "unknown"}.get(state),
        "startPixel": [u, v],
        "startIsOrigin": inside and [u, v] == [x, h - 1 - y],
        "grid": {"origin": grid["origin"], "res": res, "w": w, "h": h},
        "mapToWorld": {"dockWorld": truth["dockWorld"], "rule": truth["frames"]},
    }


def cmd_gt(a) -> int:
    import numpy as np

    import pnm

    bin_dir, runs = Path(a.bin_dir).resolve(), Path(a.runs).resolve()
    # The bins' source, from the checkout they were built in (host.py: the root of a work tree
    # only, else unknown; ledger N-29), passed to the bin as --commit and kept here.
    code = None
    if a.checkout:
        sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
        import host

        code = host.code_state(Path(a.checkout))
    commit = None
    if code and code["head"]:
        commit = code["head"] + ("+uncommitted" if code["uncommitted"] else "+untracked" if code["clean"] is False else "")
    out = {"bin": str(bin_dir / "vigil_map_truth"), "binSha256": sha256(bin_dir / "vigil_map_truth"), "checkout": a.checkout, "codeState": code, "sites": {}}
    for s in sorted(p.name for p in runs.iterdir() if (p / "map.pgm").exists() and (p / "sitemap.json").exists()):
        d = runs / s
        cmd = [str(bin_dir / "vigil_map_truth"), "--site", s, "--out", str(d / "truth.json")] + (["--commit", commit] if commit else [])
        r = subprocess.run(cmd, capture_output=True, text=True, cwd="/")
        if r.returncode != 0:
            raise SystemExit(f"{s}: vigil_map_truth exited {r.returncode}: {r.stderr.strip()}")
        truth = json.loads((d / "truth.json").read_text())
        replay = json.loads((d / f"mapping_{s}.json").read_text())
        recorded = [v for k, v in replay["provenance"]["inputs"] if k.startswith("site layout")]
        if recorded != [truth["layoutSha256"]]:
            raise SystemExit(f"{s}: the truth's layout {truth['layoutSha256']} is not the run's {recorded}")
        grid = json.loads((d / "sitemap.json").read_text())["occupancy"]
        if not np.array_equal(pnm.read(d / "map.pgm"), grid_image(grid)):
            raise SystemExit(f"{s}: map.pgm is not the site map's occupancy grid")
        (d / "gt_segmentation.pgm").write_bytes(pnm.encode(gt_image(grid, truth)))
        (d / "dock.json").write_text(json.dumps(dock_record(grid, truth), indent=1))
        out["sites"][s] = {f: sha256(d / f) for f in ("truth.json", "gt_segmentation.pgm", "dock.json", "map.pgm")}
        print(f"{s}: {out['sites'][s]}")
    (runs / "gt.json").write_text(json.dumps(out, indent=1))
    return 0


def cmd_table(a) -> int:
    bin_dir = Path(a.bin_dir).resolve()
    r = subprocess.run(table_cmd(bin_dir, Path(a.runs).resolve(), a.structure, Path(a.out).resolve()), capture_output=True, text=True)
    print(r.stdout, end="")
    if r.returncode != 0:
        print(r.stderr, file=sys.stderr)
    return r.returncode


def self_test() -> int:
    b, o = Path("/b"), Path("/o")
    assert run_cmd(b, "wing-3", o) == ["nice", "-n", "19", "/b/vigil_map_run", "--site", "wing-3", "--out", "/o/wing-3"]
    rc = rescore_cmd(b, "night", o)
    assert rc[3:] == ["/b/vigil_map_rebuild", "--dir", "/o/night", "--name", "mapping_night", "--site", "night", "--stored"], rc
    assert table_cmd(b, o, None, Path("/t.json")) == ["/b/vigil_map_scores", "--sites", "/o", "--out", "/t.json"]
    assert table_cmd(b, o, "r.json", Path("/t.json"))[3:5] == ["--structure", "r.json"]
    env = env_one_thread()
    assert env["RAYON_NUM_THREADS"] == "1" and env["OMP_NUM_THREADS"] == "1"
    # A 3 x 2 grid from (-0.04, -0.04): row 0 (bottom) u f o, row 1 (top) f f u; the map origin
    # is the cell (1, 1), image pixel (1, 0).
    g = {"origin": [-0.04, -0.04], "res": 0.04, "w": 3, "h": 2, "cells": "u1,f1,o1,f2,u1"}
    assert grid_image(g).tolist() == [[255, 255, 160], [160, 255, 0]], grid_image(g)
    assert to_pixel(g, [0.02, 0.02]) == (1.5, 0.5)
    truth = {"dockWorld": {"x": 1.0, "y": 2.0, "thRad": 0.5}, "frames": "world = dock · map",
             "rooms": [{"facesMap": [[-0.04, 0.0], [0.08, 0.0], [0.08, 0.04], [-0.04, 0.04]]}]}
    gt = gt_image(g, truth)
    assert gt.shape == (2, 3) and gt[1].tolist() == [0, 0, 0] and gt[0].tolist()[1] in (0, 255), gt
    dock = dock_record(g, truth)
    assert dock["originPixel"] == [1, 0] and dock["originCellState"] == "free" and dock["startIsOrigin"], dock
    # A room's interior is white and its outline black, as cubicasa.py draws them.
    big = {"origin": [0.0, 0.0], "res": 0.1, "w": 10, "h": 10, "cells": "f100"}
    sq = {"dockWorld": truth["dockWorld"], "frames": "", "rooms": [{"facesMap": [[0.2, 0.2], [0.8, 0.2], [0.8, 0.8], [0.2, 0.8]]}]}
    gb = gt_image(big, sq)
    # (PIL: 6 pixel centres lie inside each way; its outline takes the far row and column.)
    assert gb[5, 5] == 255 and gb[0, 0] == 0 and gb[7, 5] == 0 and gb[5, 7] == 0 and int((gb == 255).sum()) == 25, gb
    assert record_name("runs-part2.json") == "runs-part2.json"
    for bad in ("../runs.json", "a/b.json", "runs.txt", ".json"):
        try:
            record_name(bad)
        except SystemExit:
            continue
        raise AssertionError(f"--record {bad!r} accepted")
    print("sim_sites self-test ok")
    return 0


def main(argv=None) -> int:
    argv = sys.argv[1:] if argv is None else argv
    if argv == ["--self-test"]:
        return self_test()
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    r = sub.add_parser("run")
    r.add_argument("--bin-dir", required=True)
    r.add_argument("--out", required=True)
    r.add_argument("--jobs", type=int, default=1)
    r.add_argument("--sites", default=None)
    r.add_argument("--source", default="", help="what the binaries were built from (recorded in runs.json)")
    r.add_argument("--record", default="runs.json", help="the batch record's file name in OUT")
    s = sub.add_parser("rescore")
    s.add_argument("--bin-dir", required=True)
    s.add_argument("--runs", required=True)
    s.add_argument("--name", required=True, help="the file each site's rebuild writes, e.g. rescore.json")
    s.add_argument("--jobs", type=int, default=1)
    s.add_argument("--source", default="")
    t = sub.add_parser("table")
    t.add_argument("--bin-dir", required=True)
    t.add_argument("--runs", required=True)
    t.add_argument("--structure", default=None)
    t.add_argument("--out", required=True)
    gt = sub.add_parser("gt")
    gt.add_argument("--bin-dir", required=True, help="a build holding vigil_map_truth")
    gt.add_argument("--runs", required=True)
    gt.add_argument("--checkout", default=None, help="the work tree root the bins were built from (recorded; host.py code_state)")
    a = ap.parse_args(argv)
    return {"run": cmd_run, "rescore": cmd_rescore, "table": cmd_table, "gt": cmd_gt}[a.cmd](a)


if __name__ == "__main__":
    sys.exit(main())
