"""Where a G1 row's missed ground truth lies: the observed ground-truth points
of one row, from the scorer's own sampling and visibility rule, split into
those the reconstruction misses and the rest (docs/results/
recon_eval_preregistration.md, second addendum to Amendment 12, round 2
step 1; ungated, it decides nothing).

    python -I tools/recon/missed_points.py --row ROW_DIR --gt GT_MESH --out missed.json [--rec ours_mesh_3cm.ply]

ROW_DIR is a G1 row as tools/recon/run.py writes it: frames_used.json,
ours_run.json, the reconstruction and metrics.json. GT_MESH is the ground truth
that geometry.py score was given. Everything the scorer does is geometry.py's
own code, imported, not copied: read_mesh with the manifest's
T_eval_from_dataset, sample (Open3D's area sampler, seed 0, 200 000 points),
crop_mask to ours_run.json's boundsM, observed (the frames' visibility rule),
and scene_of and distances (the completion distance). So the points and the
distances are the scorer's, and the run checks them against metrics.json:
the point counts, and the completion overall and by band.

For each observed point:
- its distance to the reconstruction, the scorer's completion distance. It is
  missed when it is not within geometry.THRESH_M, which the scorer counts as
  d < 5 cm;
- its height z in the evaluation frame;
- the normal of the ground-truth face it lies on. That face is the scene's
  closest primitive, since the point was sampled on it. The normal is turned
  to face the first frame that observed the point, so floors read up-facing
  and ceilings down-facing whatever the mesh's winding. Its angle to +z is
  given;
- whether it is inside ours_run.json's boundsM. The scorer crops to boundsM
  before its visibility rule, so every scored point is inside. The sampled
  points the crop removed are counted separately, with how many of them some
  frame could observe.

The output also records the checkout's commit (host.code_state of the
repository this tool runs from) and a fine height histogram of the top band,
FINE_BAND_M in FINE_BIN_M bins, for the missed points and the rest.

With --set-aside-top-layer it also reports the completion, overall and per
band, with the points from the product's top voxel centre to the bounds' z
max set aside (top_layer_interval: derived from the row's own ours_run.json,
never given as numbers). It is labelled "reported, decides nothing".

Also reported, deciding nothing, for the missed points and the rest, per band
(and over all heights):
- "boundsMargin": the nearest face of the boundsM box (x-, x+, y-, y+, z-,
  z+), and a histogram of the distance to it;
- "xyMap": missed and observed counts per XY_CELL_M cell of the box's x/y
  extent.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import math
import sys
import time
from pathlib import Path

import numpy as np

# This tool's own directory (python -I leaves it off sys.path): the scorer.
sys.path.insert(0, str(Path(__file__).resolve().parent))
import geometry  # noqa: E402
import host  # noqa: E402

FORMAT = "vigil-recon-missed/1"
HEIGHT_BIN_M = 0.1  # [D: RECON-EVAL's round 2 brief, 0.1 m bins]
FINE_BAND_M = (2.60, 2.70)  # [D: RECON-EVAL's round 2 brief, the top 0.1 m bin of room1's misses]
FINE_BIN_M = 0.005  # [D: the same brief, 5 mm bins]
FACING_DEG = 30.0  # [D] up-facing: the camera-facing normal within 30° of +z; down-facing: within 30° of -z; side-facing: the rest
ANGLE_BIN_DEG = 10.0  # [D]
DISTANCE_EDGES_M = (0.0, 0.01, 0.02, 0.03, 0.05, 0.075, 0.1, 0.15, 0.2, 0.3, 0.5, 1.0, 2.0)  # [D]; the last bin is open
PERCENTILES = (50, 75, 90, 95, 99)
TOP_N = 20
FACES = ("x-", "x+", "y-", "y+", "z-", "z+")  # the boundsM box's faces
MARGIN_EDGES_M = (0.0, 0.03, 0.06, 0.1, 0.2, 0.3, 0.5, 1.0, 2.0)  # [D]; the last bin is open
XY_CELL_M = 0.5  # [D: RECON-EVAL's round 2 brief, a 0.5 m x/y map]


def sha256(path: Path) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def first_observer(gt_scene, pts: np.ndarray, frames: dict) -> np.ndarray:
    """Per point, the position in frames["frames"] of the first frame whose
    visibility test (geometry.observed) it passes, or -1. This runs observed's
    own loop one frame at a time, over the points no earlier frame saw, so
    `>= 0` is exactly observed's mask."""
    who = np.full(len(pts), -1, np.int64)
    for k, f in enumerate(frames["frames"]):
        todo = np.flatnonzero(who < 0)
        if len(todo) == 0:
            break
        who[todo[geometry.observed(gt_scene, pts[todo], {"frames": [f]})]] = k
    return who


def facing_normals(gt_scene, pts: np.ndarray, cams: np.ndarray) -> tuple[np.ndarray, np.ndarray, np.ndarray]:
    """The unit normal of the ground-truth face each point lies on, turned
    toward its camera; its angle to +z, degrees; and the point's distance to
    that face (about 0: it was sampled on it)."""
    O = geometry.o3d()
    if len(pts) == 0:
        return np.zeros((0, 3)), np.zeros(0), np.zeros(0)
    r = gt_scene.compute_closest_points(O.core.Tensor(pts.astype(np.float32)), nthreads=geometry.THREADS)
    n = r["primitive_normals"].numpy().astype(np.float64)
    on_face = np.linalg.norm(r["points"].numpy() - pts, axis=1)
    n[np.einsum("ij,ij->i", n, cams - pts) < 0] *= -1.0
    angle = np.degrees(np.arccos(np.clip(n[:, 2], -1.0, 1.0)))
    return n, angle, on_face


def facing_class(angle: np.ndarray) -> np.ndarray:
    """0 up-facing, 1 down-facing, 2 side-facing (FACING_DEG)."""
    return np.where(angle <= FACING_DEG, 0, np.where(angle >= 180.0 - FACING_DEG, 1, 2))


def height_edges(z: np.ndarray) -> list[float]:
    """HEIGHT_BIN_M bins over the heights' whole range, on multiples of the bin."""
    if len(z) == 0:
        return [0.0, HEIGHT_BIN_M]
    k0, k1 = math.floor(z.min() / HEIGHT_BIN_M), math.ceil(z.max() / HEIGHT_BIN_M)
    return [round(k * HEIGHT_BIN_M, 6) for k in range(k0, max(k1, k0 + 1) + 1)]


def group(sel: np.ndarray, z: np.ndarray, d: np.ndarray, angle: np.ndarray, inside: np.ndarray, z_edges: list[float]) -> dict:
    zz, dd, aa = z[sel], d[sel], angle[sel]
    cls = facing_class(aa)
    dist = {"mean": float(dd.mean()) if len(dd) else None, "max": float(dd.max()) if len(dd) else None}
    dist["percentiles"] = {str(p): float(np.percentile(dd, p)) for p in PERCENTILES} if len(dd) else {}
    edges = list(DISTANCE_EDGES_M) + [math.inf]
    return {
        "points": int(sel.sum()),
        "heightHistogram": {"binM": HEIGHT_BIN_M, "edgesM": z_edges, "counts": np.histogram(zz, z_edges)[0].tolist()},
        "distanceM": {**dist, "histogram": {"edgesM": [e if math.isfinite(e) else "inf" for e in edges], "counts": np.histogram(dd, edges)[0].tolist()}},
        "normals": {
            "facingDeg": FACING_DEG,
            "upFacing": int((cls == 0).sum()),
            "downFacing": int((cls == 1).sum()),
            "sideFacing": int((cls == 2).sum()),
            "angleToUpHistogram": {"binDeg": ANGLE_BIN_DEG, "counts": np.histogram(aa, np.arange(0.0, 180.0 + ANGLE_BIN_DEG, ANGLE_BIN_DEG))[0].tolist()},
        },
        "insideBounds": int(inside[sel].sum()),
        "outsideBounds": int((~inside[sel]).sum()),
    }


def fine_edges() -> list[float]:
    """FINE_BIN_M bins over FINE_BAND_M, the edges on multiples of the bin."""
    k0, k1 = round(FINE_BAND_M[0] / FINE_BIN_M), round(FINE_BAND_M[1] / FINE_BIN_M)
    return [round(k * FINE_BIN_M, 6) for k in range(k0, k1 + 1)]


def fine_histogram(z: np.ndarray) -> list[int]:
    """Counts of z in each fine_edges() bin (the last bin includes its top edge)."""
    return np.histogram(z, fine_edges())[0].tolist()


def top_layer_interval(run: dict) -> dict:
    """The product's top voxel layer and above, from the row's own recorded grid.

    It runs from the top voxel centre up to the bounds' z max. ours_run.json
    records the volume's bounds (boundsM, the min and max that
    vigil-mapping-lab recon.rs:319 gives Tsdf::new) and voxelM, but not the
    voxel count. So n_z is derived as vigil-mapping tsdf.rs Tsdf::new does,
    ((max[2] - min[2]) / voxel).ceil() (tsdf.rs:236). The top centre is
    Tsdf::centre's origin + (k + 0.5) * voxel at k = n_z - 1 (tsdf.rs:272),
    with origin = min (tsdf.rs Tsdf::new). The interval is empty when the top
    centre lies above the z max, which happens when the division leaves less
    than half a voxel."""
    b = run["boundsM"]
    z0, z1, v = float(b[2]), float(b[5]), float(run["voxelM"])
    nz = math.ceil((z1 - z0) / v)
    lo = z0 + (float(nz - 1) + 0.5) * v
    return {
        "fields": {"boundsM[2]": z0, "boundsM[5]": z1, "voxelM": v},
        "nZ": nz,
        "nZDerivation": "ceil((boundsM[5] - boundsM[2]) / voxelM), as vigil-mapping tsdf.rs Tsdf::new (tsdf.rs:236); n_z is not recorded",
        "topCentreDerivation": "boundsM[2] + ((n_z - 1) + 0.5) * voxelM, as tsdf.rs Tsdf::centre (tsdf.rs:272)",
        "intervalM": [lo, z1],
    }


def set_aside(d: np.ndarray, z: np.ndarray, missed: np.ndarray, interval: list[float], recorded_cm: float | None) -> dict:
    """Completion overall and per band with the points in `interval` (inclusive) set aside."""
    lo, hi = interval
    out = (z >= lo) & (z <= hi)
    keep = ~out
    bands = {}
    for blo, bhi in geometry.BANDS_M:
        g = keep & (z >= blo) & (z < bhi)
        bands[f"{blo}-{bhi}"] = {"pointsKept": int(g.sum()), "pointsSetAside": int((out & (z >= blo) & (z < bhi)).sum()), "completionCm": float(d[g].mean() * 100) if g.any() else None}
    return {
        "label": "reported, decides nothing",
        "pointsSetAside": int(out.sum()),
        "missedSetAside": int((out & missed).sum()),
        "pointsKept": int(keep.sum()),
        "completionCm": float(d[keep].mean() * 100) if keep.any() else None,
        "recordedCompletionCm": recorded_cm,
        "bands": bands,
    }


def margin_to_bounds(p: np.ndarray, b: np.ndarray) -> np.ndarray:
    """Distance from each point to the nearest face of the bounds box (negative outside)."""
    return np.minimum((p - b[0]).min(axis=1), (b[1] - p).min(axis=1))


def nearest_face(p: np.ndarray, b: np.ndarray) -> tuple[np.ndarray, np.ndarray]:
    """Per point, the index into FACES of the bounds box's nearest face (b: the min
    and max rows) and the distance to it (negative outside)."""
    if len(p) == 0:
        return np.zeros(0, np.int64), np.zeros(0)
    m = np.stack([p[:, 0] - b[0][0], b[1][0] - p[:, 0], p[:, 1] - b[0][1], b[1][1] - p[:, 1], p[:, 2] - b[0][2], b[1][2] - p[:, 2]], axis=1)
    face = np.argmin(m, axis=1)
    return face, m[np.arange(len(p)), face]


def band_masks(z: np.ndarray) -> dict:
    """All points, then geometry.BANDS_M's bands (lo <= z < hi), by name."""
    return {"all": np.ones(len(z), bool), **{f"{lo}-{hi}": (z >= lo) & (z < hi) for lo, hi in geometry.BANDS_M}}


def bounds_margins(sel: np.ndarray, z: np.ndarray, face: np.ndarray, margin: np.ndarray) -> dict:
    """Per band, for the points in `sel`: how many lie nearest each face of
    the bounds, and a histogram of their distance to it (MARGIN_EDGES_M)."""
    edges = list(MARGIN_EDGES_M) + [math.inf]
    return {
        name: {f: {"points": int((g & sel & (face == k)).sum()), "marginCounts": np.histogram(margin[g & sel & (face == k)], edges)[0].tolist()} for k, f in enumerate(FACES)}
        for name, g in band_masks(z).items()
    }


def xy_map(p: np.ndarray, missed: np.ndarray, z: np.ndarray, b: np.ndarray) -> dict:
    """Missed and observed points per XY_CELL_M cell of the bounds' x/y
    extent, per band: rows are y cells from boundsM's y min, columns x cells
    from its x min."""
    nx = max(1, math.ceil((b[1][0] - b[0][0]) / XY_CELL_M))
    ny = max(1, math.ceil((b[1][1] - b[0][1]) / XY_CELL_M))
    i = np.clip(np.floor((p[:, 0] - b[0][0]) / XY_CELL_M).astype(np.int64), 0, nx - 1) if len(p) else np.zeros(0, np.int64)
    j = np.clip(np.floor((p[:, 1] - b[0][1]) / XY_CELL_M).astype(np.int64), 0, ny - 1) if len(p) else np.zeros(0, np.int64)
    bands = {}
    for name, g in band_masks(z).items():
        mc, oc = np.zeros((ny, nx), np.int64), np.zeros((ny, nx), np.int64)
        np.add.at(mc, (j[g & missed], i[g & missed]), 1)
        np.add.at(oc, (j[g], i[g]), 1)
        bands[name] = {"missed": mc.tolist(), "observed": oc.tolist()}
    return {"cellM": XY_CELL_M, "originM": [float(b[0][0]), float(b[0][1])], "nx": nx, "ny": ny, "layout": "rows are y cells, columns x cells", "bands": bands}


def recorded(metrics: dict, rec: Path) -> dict | None:
    """The reconstruction's observed-ground-truth entry in metrics.json (keyed by the path it was scored at)."""
    for key, e in metrics.get("reconstructions", {}).items():
        if key == str(rec) or Path(key).name == rec.name:
            return e["observedGroundTruth"]
    return None


def same(a: float, b: float) -> bool:
    return abs(a - b) <= 1e-9 * max(1.0, abs(b))


def missed_points(row: Path, gt_path: Path, rec_name: str = "ours_mesh_3cm.ply", top_n: int = TOP_N, set_aside_top_layer: bool = False) -> dict:
    t0 = time.time()
    frames = geometry.load_frames(row / "frames_used.json")
    run = json.loads((row / "ours_run.json").read_text())
    rec = row / rec_name
    # As geometry.score: the ground truth in the evaluation frame, its samples, the crop, the visibility rule.
    T = geometry.matrix(frames["T_eval_from_dataset"])
    bounds = geometry.bounds_of(run)
    gt = geometry.read_mesh(gt_path, T)
    gt_scene = geometry.scene_of(gt)
    sampled = geometry.sample(gt)
    inb = geometry.crop_mask(sampled, bounds)
    in_pts = sampled[inb]
    who = first_observer(gt_scene, in_pts, frames)
    pts, who = in_pts[who >= 0], who[who >= 0]
    # As geometry.score_one: the completion distance to the reconstruction.
    mesh = geometry.read_mesh(rec, allow_empty=True)
    d = geometry.distances(geometry.scene_of(mesh), pts) if len(mesh.triangles) else np.full(len(pts), np.inf)
    cams = np.array([geometry.matrix(f["T_eval_cam"])[:3, 3] for f in frames["frames"]])[who] if len(who) else np.zeros((0, 3))
    normals, angle, on_face = facing_normals(gt_scene, pts, cams)
    z = pts[:, 2]
    inside = geometry.crop_mask(pts, bounds)
    face, margin = nearest_face(pts, bounds)
    missed = ~(d < geometry.THRESH_M)
    z_edges = height_edges(z)

    bands = {}
    for lo, hi in geometry.BANDS_M:
        g = (z >= lo) & (z < hi)
        bands[f"{lo}-{hi}"] = {"points": int(g.sum()), "missed": int((g & missed).sum()), "completionCm": float(d[g].mean() * 100) if g.any() else None}

    # The samples the scorer's crop removed, and how many of them some frame could observe.
    out_pts = sampled[~inb]
    out_seen = first_observer(gt_scene, out_pts, frames) >= 0 if len(out_pts) else np.zeros(0, bool)
    sides = {
        "aboveTop": out_pts[:, 2] > bounds[1][2],
        "belowBottom": out_pts[:, 2] < bounds[0][2],
        "outsideXY": np.any((out_pts[:, :2] < bounds[0][:2]) | (out_pts[:, :2] > bounds[1][:2]), axis=1),
    }
    seen_above = out_pts[sides["aboveTop"] & out_seen]
    outside = {
        "note": "not scored: geometry.score crops the samples to boundsM before its visibility rule",
        "points": int(len(out_pts)),
        "observed": int(out_seen.sum()),
        "bySide": {k: {"points": int(m.sum()), "observed": int((m & out_seen).sum())} for k, m in sides.items()},
        "observedAboveTopHeightM": {"min": float(seen_above[:, 2].min()), "max": float(seen_above[:, 2].max())} if len(seen_above) else None,
    }

    miss_idx = np.flatnonzero(missed)
    order = miss_idx[np.argsort(-d[miss_idx], kind="stable")][:top_n]
    cls_names = ("up-facing", "down-facing", "side-facing")
    largest = [
        {
            "xyzM": [float(v) for v in pts[i]],
            "distanceM": float(d[i]),
            "normal": [float(v) for v in normals[i]],
            "angleToUpDeg": float(angle[i]),
            "facing": cls_names[int(facing_class(angle[i : i + 1])[0])],
            "firstFrame": frames["frames"][int(who[i])].get("index", int(who[i])),
            "insideBounds": bool(inside[i]),
            "marginToBoundsM": float(margin_to_bounds(pts[i : i + 1], bounds)[0]),
        }
        for i in order
    ]

    checks, m = None, None
    metrics_path = row / "metrics.json"
    if metrics_path.exists():
        metrics = json.loads(metrics_path.read_text())
        m = recorded(metrics, rec)
        ours_cm = float(d.mean() * 100) if len(d) else float("nan")
        checks = {
            "groundTruthSampledInBounds": [int(inb.sum()), metrics.get("groundTruthSampledInBounds")],
            "groundTruthObserved": [int(len(pts)), metrics.get("groundTruthObserved")],
            "groundTruthAsScored": metrics.get("groundTruth") == str(gt_path),
        }
        if m is not None:
            checks["completionCm"] = [ours_cm, m["completionCm"]]
            checks["bandsCompletionCm"] = {k: [bands[k]["completionCm"], m["bands"][k]["completionCm"]] for k in bands if k in m.get("bands", {})}
        pairs = [checks["groundTruthSampledInBounds"], checks["groundTruthObserved"]]
        floats = [checks.get("completionCm")] + list(checks.get("bandsCompletionCm", {}).values())
        checks["matchesMetrics"] = (
            m is not None
            and all(a == b for a, b in pairs)
            and all(p is not None and p[0] is not None and p[1] is not None and same(p[0], p[1]) for p in floats)
        )

    aside = None
    if set_aside_top_layer:
        aside = top_layer_interval(run)
        aside.update(set_aside(d, z, missed, aside["intervalM"], m["completionCm"] if m else None))
        aside["rule"] = "points with the top voxel centre <= z <= boundsM z max set aside, the interval derived from this row's ours_run.json"
        for k, b in aside["bands"].items():
            b["recordedCompletionCm"] = m["bands"][k]["completionCm"] if m and k in m.get("bands", {}) else None

    here = Path(__file__).resolve().parent
    return {
        "format": FORMAT,
        "purpose": "second addendum to Amendment 12, round 2 step 1: where the observed ground truth the scorer counts as missed lies; ungated, decides nothing",
        "row": str(row),
        "reconstruction": rec_name,
        "inputs": {str(p): sha256(p) for p in [row / "frames_used.json", row / "ours_run.json", rec, metrics_path, gt_path] if p.exists()},
        "programs": {str(p): sha256(p) for p in [Path(__file__).resolve(), here / "geometry.py", here / "meshio.py"]},
        "code": host.code_state(here.parent.parent),
        "open3d": geometry.o3d().__version__,
        "boundsM": run["boundsM"],
        "missedRule": f"not within {geometry.THRESH_M} m of the reconstruction (the scorer's d < {geometry.THRESH_M} counts)",
        "facingRule": f"normal of the ground-truth face, turned toward the first observing frame; up-facing within {FACING_DEG} deg of +z, down-facing within {FACING_DEG} deg of -z, side-facing otherwise [D]",
        "observedPoints": int(len(pts)),
        "missedPoints": int(missed.sum()),
        "maxDistanceToOwnFaceM": float(on_face.max()) if len(on_face) else None,
        "zeroNormals": int((np.linalg.norm(normals, axis=1) == 0).sum()) if len(normals) else 0,
        "missed": group(missed, z, d, angle, inside, z_edges),
        "notMissed": group(~missed, z, d, angle, inside, z_edges),
        "bands": bands,
        **({"setAsideTopLayer": aside} if aside is not None else {}),
        "boundsMargin": {
            "label": "reported, decides nothing",
            "faces": list(FACES),
            "marginEdgesM": list(MARGIN_EDGES_M) + ["inf"],
            "missed": bounds_margins(missed, z, face, margin),
            "notMissed": bounds_margins(~missed, z, face, margin),
        },
        "xyMap": {"label": "reported, decides nothing", **xy_map(pts, missed, z, bounds)},
        "topBandFine": {"rangeM": list(FINE_BAND_M), "binM": FINE_BIN_M, "edgesM": fine_edges(), "missed": fine_histogram(z[missed]), "notMissed": fine_histogram(z[~missed])},
        "outsideBoundsNotScored": outside,
        "largestMisses": largest,
        "checksAgainstMetrics": checks,
        "seconds": time.time() - t0,
    }


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--row", type=Path, required=True, help="the G1 row directory (frames_used.json, ours_run.json, metrics.json, the mesh)")
    ap.add_argument("--gt", type=Path, required=True, help="the ground-truth mesh geometry.py score was given")
    ap.add_argument("--rec", default="ours_mesh_3cm.ply", help="the reconstruction in the row (default: the product's 3 cm mesh)")
    ap.add_argument("--top", type=int, default=TOP_N)
    ap.add_argument("--set-aside-top-layer", action="store_true",
                    help="also report completion with the points from the top voxel centre to the bounds' z max set aside (derived from ours_run.json; reported, decides nothing)")
    ap.add_argument("--out", type=Path, required=True)
    a = ap.parse_args(argv)
    if a.out.exists():
        ap.error(f"{a.out} exists")
    res = missed_points(a.row, a.gt, a.rec, a.top, a.set_aside_top_layer)
    a.out.write_text(json.dumps(res, indent=1) + "\n")
    c = res["checksAgainstMetrics"]
    print(
        f"{a.out}: {res['missedPoints']} of {res['observedPoints']} observed points missed; "
        f"matches metrics.json: {c['matchesMetrics'] if c else 'no metrics.json'}; {res['seconds']:.0f} s"
    )
    s = res.get("setAsideTopLayer")
    if s:
        lo, hi = s["intervalM"]
        print(
            f"set aside ({s['label']}): z from {lo!r} to {hi!r} m (n_z {s['nZ']}), {s['pointsSetAside']} points; "
            f"completion {s['completionCm']} cm (recorded {s['recordedCompletionCm']} cm)"
        )
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
