"""Are two product runs the same SLAM result? For checks such as "the map extent does
not move the trajectory": the two runs' TUM trajectories byte for byte, their accepted
loop closures and every loop-closure edge of the final graph (vigil_slam_log run's JSON:
loop_closures, loop_edges), and what else differs between the two reports.

    python -I compare_runs.py RUN_A.json RUN_B.json [--out compare.json]
    python -I compare_runs.py --extent RUN.json        the map extents that hold a run

Each RUN.json names its TUM file (trajectory.file, beside it). Exit status 0 if the
trajectories, closures and closure edges are identical, 1 otherwise.

--extent: the smallest map half-extent (the grid spans ±e around the map origin, the
first pose) that holds the run's trajectory, the largest |x| or |y| over its poses
rounded up to whole cells plus one cell; and beside it an extent that holds every ray
end: that trajectory extent plus the longest range the product maps (MAX_RANGE_M, 8 m)
plus the farthest laser mount from the base, rounded the same way (a bound: every return
is within that range of its laser).
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import sys

# Report fields expected to differ between two runs of one binary on one log.
RUN_ONLY = {"runtime", "config", "config_changed_from_default", "occupancy_bounds", "code", "trajectory"}


def sha256(path: str) -> str:
    with open(path, "rb") as f:
        return hashlib.sha256(f.read()).hexdigest()


def load(path: str) -> tuple[dict, str]:
    with open(path) as f:
        report = json.load(f)
    return report, os.path.join(os.path.dirname(os.path.abspath(path)), report["trajectory"]["file"])


def compare(a_path: str, b_path: str) -> dict:
    (a, a_tum), (b, b_tum) = load(a_path), load(b_path)
    out = {
        "a": {"report": a_path, "tum": a_tum, "tum_sha256": sha256(a_tum), "map_half_extent_m": a["config"]["map_half_extent_m"]},
        "b": {"report": b_path, "tum": b_tum, "tum_sha256": sha256(b_tum), "map_half_extent_m": b["config"]["map_half_extent_m"]},
    }
    out["trajectory_identical"] = out["a"]["tum_sha256"] == out["b"]["tum_sha256"]
    out["loop_closures_identical"] = a.get("loop_closures") == b.get("loop_closures")
    out["loop_edges_identical"] = a.get("loop_edges") == b.get("loop_edges")
    out["loop_closures"] = [len(a.get("loop_closures", [])), len(b.get("loop_closures", []))]
    out["loop_edges"] = [len(a.get("loop_edges", [])), len(b.get("loop_edges", []))]
    compared = {"loop_closures", "loop_edges"}
    out["other_differing_fields"] = sorted(k for k in set(a) | set(b) if k not in RUN_ONLY | compared and a.get(k) != b.get(k))
    out["identical"] = out["trajectory_identical"] and out["loop_closures_identical"] and out["loop_edges_identical"]
    return out


MAX_RANGE_M = 8.0  # vigil-mapping scan.rs MAX_RANGE_M


def extents(run_path: str) -> dict:
    """The map extents that hold a run (module docs, --extent)."""
    report, tum = load(run_path)
    res = report["config"]["map_res_m"]
    reach = 0.0
    with open(tum) as f:
        for line in f:
            w = line.split()
            if len(w) == 8 and not w[0].startswith("#"):
                reach = max(reach, abs(float(w[1])), abs(float(w[2])))
    mount = report["log"]["laser_in_base_min_max"]
    mount_m = max(abs(v) for k in ("x", "y") for v in mount[k])
    cells = lambda m: (int(m / res - 1e-9) + 1 + 1) * res  # noqa: E731  whole cells, then one more
    return {"map_res_m": res, "trajectory_reach_m": reach, "holds_trajectory_m": round(cells(reach), 6),
            "holds_every_ray_end_m": round(cells(reach + MAX_RANGE_M + mount_m), 6), "laser_mount_m": mount_m,
            "run_half_extent_m": report["config"]["map_half_extent_m"], "touches_edge": (report.get("occupancy_bounds") or {}).get("touches_edge")}


def main(argv=None) -> int:
    p = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    p.add_argument("a")
    p.add_argument("b", nargs="?")
    p.add_argument("--extent", action="store_true")
    p.add_argument("--out")
    a = p.parse_args(argv)
    if a.extent:
        print(json.dumps(extents(a.a), indent=1))
        return 0
    if a.b is None:
        p.error("give two run reports, or --extent and one")
    r = compare(a.a, a.b)
    text = json.dumps(r, indent=1)
    print(text)
    if a.out:
        with open(a.out, "w") as f:
            f.write(text + "\n")
    return 0 if r["identical"] else 1


if __name__ == "__main__":
    sys.exit(main())
