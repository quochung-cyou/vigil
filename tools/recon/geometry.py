"""Geometry of a reconstruction against the ground truth, and the Open3D
baseline on the same frames (docs/results/recon_eval_preregistration.md, G1, G2).

    python -I tools/recon/geometry.py fuse  --frames frames_used.json --run ours_run.json --out o3d_mesh.ply
    python -I tools/recon/geometry.py score --frames frames_used.json --run ours_run.json \
        --gt GT_MESH --rec ours_mesh_3cm.ply [--rec o3d_mesh.ply ...] [--gt-culled CULLED_MESH] --out metrics.json

fuse: Open3D's VoxelBlockGrid TSDF (Q.-Y. Zhou, J. Park, V. Koltun, "Open3D: A
Modern Library for 3D Data Processing", arXiv:1801.09847; MIT licence) on the
CPU, with the product's settings: voxel 3 cm, truncation 3 voxels (9 cm), depth
up to 3 m, mesh at weight 3; cropped to the product's volume bounds.

score, as pre-registered (iMAP, E. Sucar et al., ICCV 2021; Atlas, Z. Murez et
al., ECCV 2020; definitions of A. Knapitsch et al., Tanks and Temples, TOG 2017):

- 200 000 points sampled by area from every mesh (Open3D's sampler, seed 0);
- the ground truth's points kept are those the frames used could observe: in
  at least one frame the point projects into the image within 3 m and the
  first ground-truth surface along the ray is within 2 cm of it;
- both sides cropped to the product's volume bounds;
- accuracy: mean exact distance from reconstruction points to the ground-truth
  mesh; completion: mean exact distance from the observed ground-truth points
  to the reconstruction mesh; completion ratio and recall: share of those
  within 5 cm; precision: share of reconstruction points within 5 cm of the
  ground truth; F = 2PR / (P + R); each also by height band;
- reported, ungated: "belowBandsTop", the same metrics over the points with
  z < the bands' top (BANDS_TOP_M, 2.7 m; half-open as the bands are), points
  below 0 included, for every reconstruction alike: a volume whose bounds
  reach above 2.7 m is scored there too (Amendment 12, round 2);
- with --gt-culled (NICE-SLAM's published culled Replica meshes): the same,
  the culled mesh's own points as the ground-truth side, without the
  visibility rule (comparable with the literature; ungated).
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

import numpy as np

# This tool's own directory (python -I leaves it off sys.path): its sibling modules.
sys.path.insert(0, str(Path(__file__).resolve().parent))
import meshio  # noqa: E402

VOXEL_M = 0.03  # vigil-mapping tsdf.rs VOXEL_M
TRUNC_VOXELS = 3.0  # tsdf.rs TRUNC_M = 0.09 m
MAX_DEPTH_M = 3.0  # tsdf.rs MAX_DEPTH_M
MESH_MIN_WEIGHT = 3.0  # vigil-mapping-lab run.rs MESH_MIN_WEIGHT
SAMPLES = 200_000
THRESH_M = 0.05
VISIBLE_TOL_M = 0.02
BANDS_M = [(0.0, 0.5), (0.5, 1.5), (1.5, 2.7)]
BANDS_TOP_M = BANDS_M[-1][1]  # the "belowBandsTop" reading's edge: the pre-registered bands' top
THREADS = 2


def o3d():
    import open3d

    return open3d


def load_frames(path: Path) -> dict:
    m = json.loads(path.read_text())
    if m.get("format") != "vigil-recon-frames/1":
        raise SystemExit(f"{path}: not a frame manifest")
    return m


def matrix(v) -> np.ndarray:
    return np.array(v, dtype=np.float64).reshape(4, 4)


def bounds_of(run: dict) -> np.ndarray:
    b = np.array(run["boundsM"], float)
    return b.reshape(2, 3)


def crop_mask(p: np.ndarray, b: np.ndarray) -> np.ndarray:
    return np.all((p >= b[0]) & (p <= b[1]), axis=1)


def fuse_open3d(frames: dict, bounds: np.ndarray, weight_threshold: float = MESH_MIN_WEIGHT):
    O = o3d()
    dev = O.core.Device("CPU:0")
    vbg = O.t.geometry.VoxelBlockGrid(
        attr_names=("tsdf", "weight"),
        attr_dtypes=(O.core.float32, O.core.float32),
        attr_channels=((1), (1)),
        voxel_size=VOXEL_M,
        block_resolution=16,
        block_count=100_000,
        device=dev,
    )
    for f in frames["frames"]:
        depth = O.t.io.read_image(f["depth"]).to(dev)
        K = O.core.Tensor(np.array([[f["fx"], 0, f["cx"]], [0, f["fy"], f["cy"]], [0, 0, 1]], np.float64))
        ext = O.core.Tensor(np.linalg.inv(matrix(f["T_eval_cam"])))
        blocks = vbg.compute_unique_block_coordinates(depth, K, ext, f["depth_scale"], MAX_DEPTH_M, TRUNC_VOXELS)
        vbg.integrate(blocks, depth, K, ext, f["depth_scale"], MAX_DEPTH_M, TRUNC_VOXELS)
    try:
        mesh = vbg.extract_triangle_mesh(weight_threshold=weight_threshold).to_legacy()
    except RuntimeError as e:
        # Open3D 0.20 raises, rather than returning an empty mesh, when no voxel
        # reaches the weight threshold (every surface seen by fewer frames).
        if "has shape {0}" not in str(e):
            raise
        return O.geometry.TriangleMesh()
    box = O.geometry.AxisAlignedBoundingBox(bounds[0], bounds[1])
    return mesh.crop(box)


def write_mesh(path: Path, mesh) -> None:
    """A mesh as PLY; an empty one as a valid PLY with no elements (Open3D will not write it)."""
    if len(mesh.triangles) == 0:
        path.write_bytes(
            b"ply\nformat binary_little_endian 1.0\nelement vertex 0\nproperty float x\nproperty float y\nproperty float z\n"
            b"element face 0\nproperty list uchar int vertex_indices\nend_header\n"
        )
    else:
        o3d().io.write_triangle_mesh(str(path), mesh)


def read_mesh(path: Path, T: np.ndarray | None = None, allow_empty: bool = False):
    mesh = meshio.read_mesh(path)
    if len(mesh.triangles) == 0 and not allow_empty:
        raise SystemExit(f"{path}: no triangles")
    if T is not None:
        mesh.transform(T)
    return mesh


def sample(mesh, n: int = SAMPLES) -> np.ndarray:
    O = o3d()
    O.utility.random.seed(0)
    return np.asarray(mesh.sample_points_uniformly(number_of_points=n).points)


def scene_of(mesh):
    O = o3d()
    s = O.t.geometry.RaycastingScene(nthreads=THREADS)
    s.add_triangles(O.t.geometry.TriangleMesh.from_legacy(mesh))
    return s


def distances(scene, pts: np.ndarray) -> np.ndarray:
    O = o3d()
    if len(pts) == 0:
        return np.zeros(0)
    return scene.compute_distance(O.core.Tensor(pts.astype(np.float32)), nthreads=THREADS).numpy()


def observed(gt_scene, pts: np.ndarray, frames: dict) -> np.ndarray:
    """Which ground-truth points some frame used could see (see the module doc)."""
    O = o3d()
    seen = np.zeros(len(pts), bool)
    for f in frames["frames"]:
        todo = np.flatnonzero(~seen)
        if len(todo) == 0:
            break
        T = matrix(f["T_eval_cam"])
        c = T[:3, 3]
        q = (pts[todo] - c) @ T[:3, :3]  # camera frame
        z = q[:, 2]
        ok = (z > 1e-6) & (z <= MAX_DEPTH_M)
        u = f["fx"] * q[:, 0] / np.where(ok, z, 1) + f["cx"]
        v = f["fy"] * q[:, 1] / np.where(ok, z, 1) + f["cy"]
        ok &= (u >= -0.5) & (u < f["width"] - 0.5) & (v >= -0.5) & (v < f["height"] - 0.5)
        idx = todo[ok]
        if len(idx) == 0:
            continue
        d = pts[idx] - c
        dist = np.linalg.norm(d, axis=1)
        rays = np.concatenate([np.tile(c, (len(idx), 1)), d / dist[:, None]], 1).astype(np.float32)
        hit = gt_scene.cast_rays(O.core.Tensor(rays), nthreads=THREADS)["t_hit"].numpy()
        seen[idx[np.abs(hit - dist) <= VISIBLE_TOL_M]] = True
    return seen


def summary(acc_d: np.ndarray, comp_d: np.ndarray) -> dict:
    p = float(np.mean(acc_d < THRESH_M)) if len(acc_d) else float("nan")
    r = float(np.mean(comp_d < THRESH_M)) if len(comp_d) else float("nan")
    return {
        "accuracyCm": float(np.mean(acc_d) * 100) if len(acc_d) else float("nan"),
        "completionCm": float(np.mean(comp_d) * 100) if len(comp_d) else float("nan"),
        "completionRatio5cm": r,
        "precision5cm": p,
        "recall5cm": r,
        "fscore5cm": 2 * p * r / (p + r) if p + r > 0 else 0.0,
        "reconstructionPoints": int(len(acc_d)),
        "groundTruthPoints": int(len(comp_d)),
    }


def below_bands_top(s: dict) -> dict:
    """The "belowBandsTop" entry: a summary over the points with z < the bands' top, labelled."""
    return {"label": "reported, ungated", "zBelowM": BANDS_TOP_M, **s}


def score_one(rec_mesh, gt_scene, gt_pts: np.ndarray, bounds: np.ndarray) -> dict:
    if len(rec_mesh.triangles) == 0:
        # No surface: no accuracy to measure, and nothing of the ground truth complete.
        none = lambda g: summary(np.zeros(0), np.full(int(g.sum()), np.inf))
        out = {"empty": True, **none(np.ones(len(gt_pts), bool))}
        out["bands"] = {f"{lo}-{hi}": none((gt_pts[:, 2] >= lo) & (gt_pts[:, 2] < hi)) for lo, hi in BANDS_M}
        out["belowBandsTop"] = below_bands_top(none(gt_pts[:, 2] < BANDS_TOP_M))
        return out
    rec_pts = sample(rec_mesh)
    rec_pts = rec_pts[crop_mask(rec_pts, bounds)]
    acc_d = distances(gt_scene, rec_pts)
    comp_d = distances(scene_of(rec_mesh), gt_pts)
    out = summary(acc_d, comp_d)
    out["bands"] = {}
    for lo, hi in BANDS_M:
        a = (rec_pts[:, 2] >= lo) & (rec_pts[:, 2] < hi)
        g = (gt_pts[:, 2] >= lo) & (gt_pts[:, 2] < hi)
        out["bands"][f"{lo}-{hi}"] = summary(acc_d[a], comp_d[g])
    out["belowBandsTop"] = below_bands_top(summary(acc_d[rec_pts[:, 2] < BANDS_TOP_M], comp_d[gt_pts[:, 2] < BANDS_TOP_M]))
    return out


def score(frames: dict, run: dict, gt_path: Path, recs: list[Path], gt_culled: Path | None) -> dict:
    T = matrix(frames["T_eval_from_dataset"])
    bounds = bounds_of(run)
    gt = read_mesh(gt_path, T)
    gt_scene = scene_of(gt)
    gt_pts = sample(gt)
    gt_pts = gt_pts[crop_mask(gt_pts, bounds)]
    seen = observed(gt_scene, gt_pts, frames)
    gt_obs = gt_pts[seen]
    out = {
        "format": "vigil-recon-geometry/1",
        "groundTruth": str(gt_path),
        "groundTruthSampledInBounds": int(len(gt_pts)),
        "groundTruthObserved": int(len(gt_obs)),
        "framesUsed": len(frames["frames"]),
        "boundsM": run["boundsM"],
        "thresholdM": THRESH_M,
        "visibleToleranceM": VISIBLE_TOL_M,
        "reconstructions": {},
    }
    culled = None
    if gt_culled is not None:
        c = read_mesh(gt_culled, T)
        cp = sample(c)
        culled = (scene_of(c), cp[crop_mask(cp, bounds)])
    for r in recs:
        mesh = read_mesh(r, allow_empty=True)
        entry = {"observedGroundTruth": score_one(mesh, gt_scene, gt_obs, bounds)}
        if culled is not None:
            entry["niceSlamCulledGroundTruth"] = score_one(mesh, culled[0], culled[1], bounds)
        out["reconstructions"][str(r)] = entry
    return out


GAP_REACH_M = 3.0  # pre-registered: the ground truth within 3 m of the path


def gap(frames: dict, path: dict, gt_path: Path, recs: list[Path]) -> dict:
    """The sensor-gap measurement (pre-registration, "Sensor gap"): completion
    ratio (< 5 cm) by height band of the ground truth within GAP_REACH_M
    (horizontally) of the path's floor positions, whatever was in view."""
    from scipy.spatial import cKDTree

    T = matrix(frames["T_eval_from_dataset"])
    gt = read_mesh(gt_path, T)
    pts = sample(gt)
    xy = np.array([p[:2] for p in path["poses"]], float)
    near = cKDTree(xy).query(pts[:, :2], workers=THREADS)[0] <= GAP_REACH_M
    pts = pts[near & (pts[:, 2] >= BANDS_M[0][0]) & (pts[:, 2] < BANDS_M[-1][1])]
    out = {"format": "vigil-recon-gap/1", "groundTruth": str(gt_path), "groundTruthPoints": int(len(pts)), "reachM": GAP_REACH_M, "reconstructions": {}}
    for r in recs:
        d = distances(scene_of(read_mesh(r)), pts)
        bands = {f"{lo}-{hi}": float(np.mean(d[(pts[:, 2] >= lo) & (pts[:, 2] < hi)] < THRESH_M)) for lo, hi in BANDS_M}
        out["reconstructions"][str(r)] = {"completionRatio5cm": float(np.mean(d < THRESH_M)), "bands": bands}
    return out


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    g = sub.add_parser("gap")
    g.add_argument("--frames", type=Path, required=True)
    g.add_argument("--path", type=Path, required=True)
    g.add_argument("--gt", type=Path, required=True)
    g.add_argument("--rec", type=Path, action="append", required=True)
    g.add_argument("--out", type=Path, required=True)
    f = sub.add_parser("fuse")
    f.add_argument("--frames", type=Path, required=True)
    f.add_argument("--run", type=Path, required=True)
    f.add_argument("--out", type=Path, required=True)
    f.add_argument("--weight-threshold", type=float, default=MESH_MIN_WEIGHT, help="mesh voxels fused from at least this many frames (pre-registered: 3)")
    s = sub.add_parser("score")
    s.add_argument("--frames", type=Path, required=True)
    s.add_argument("--run", type=Path, required=True)
    s.add_argument("--gt", type=Path, required=True)
    s.add_argument("--rec", type=Path, action="append", required=True)
    s.add_argument("--gt-culled", type=Path)
    s.add_argument("--out", type=Path, required=True)
    a = ap.parse_args(argv)
    if a.out.exists():
        ap.error(f"{a.out} exists")
    frames = load_frames(a.frames)
    if a.cmd == "gap":
        res = gap(frames, json.loads(a.path.read_text()), a.gt, a.rec)
        a.out.write_text(json.dumps(res, indent=1) + "\n")
        for r, e in res["reconstructions"].items():
            print(f"{r}: completion {e['completionRatio5cm']:.3f} by band {e['bands']}")
        return 0
    run = json.loads(a.run.read_text())
    if a.cmd == "fuse":
        O = o3d()
        mesh = fuse_open3d(frames, bounds_of(run), a.weight_threshold)
        write_mesh(a.out, mesh)
        print(f"{a.out}: {len(mesh.triangles)} triangles (Open3D {O.__version__})")
    else:
        res = score(frames, run, a.gt, a.rec, a.gt_culled)
        res["open3d"] = o3d().__version__
        a.out.write_text(json.dumps(res, indent=1) + "\n")
        for r, e in res["reconstructions"].items():
            m = e["observedGroundTruth"]
            print(f"{Path(r).name}: acc {m['accuracyCm']:.2f} cm, comp {m['completionCm']:.2f} cm, F {m['fscore5cm']:.3f}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
