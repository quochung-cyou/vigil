"""O1 baseline, step 2: Mask R-CNN's instance masks lifted to 3-D with each frame's depth and pose,
the points of one COCO class clustered (Open3D DBSCAN, eps 5 cm, at least 50 points [D, the
pre-registration's]) into boxes (docs/results/recon_eval_preregistration.md, section 4 O1).

  python -I maskrcnn_boxes.py --manifest MANIFEST.json --frames-used FRAMES_USED.json --masks DIR --out BOXES.json

Per kept instance (maskrcnn_detect.py), its mask's pixels with depth (within the 3 m limit the
product has) back-projected into the evaluation frame, each point carrying its instance's
score. Per COCO class: the points thinned to one per VOXEL_M voxel [D: bounds memory and makes
DBSCAN's 50 points ~50 cm^2 of surface; Open3D voxel_down_sample, scores averaged], then
DBSCAN; each cluster a box as the ground truth's (boxes.box_of_points: minimum-area floor
rectangle, z from the lowest to the highest point), scored by the mean score of its points [D].
Writes "vigil-recon-boxes/1": {"boxes": [{kind, coco_class, score, points, box}]}.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import numpy as np  # noqa: E402

import boxes  # noqa: E402
import manifest as mf  # noqa: E402
from maskrcnn_detect import COCO_CLASSES, select_frames, unpack_masks  # noqa: E402

FORMAT = "vigil-recon-boxes/1"
EPS_M = 0.05
MIN_POINTS = 50
VOXEL_M = 0.01


def thin(points: np.ndarray, scores: np.ndarray, voxel: float) -> tuple[np.ndarray, np.ndarray]:
    """One point per voxel (the mean of its points) with the mean score (Open3D voxel_down_sample)."""
    import open3d as o3d

    if len(points) == 0:
        return points.reshape(0, 3), scores
    pc = o3d.geometry.PointCloud(o3d.utility.Vector3dVector(points))
    pc.colors = o3d.utility.Vector3dVector(np.column_stack([scores, np.zeros_like(scores), np.zeros_like(scores)]))
    d = pc.voxel_down_sample(voxel)
    return np.asarray(d.points), np.asarray(d.colors)[:, 0]


def clusters(points: np.ndarray, eps: float = EPS_M, min_points: int = MIN_POINTS) -> np.ndarray:
    """DBSCAN labels (-1: noise), Open3D's cluster_dbscan."""
    import open3d as o3d

    if len(points) == 0:
        return np.zeros(0, int)
    pc = o3d.geometry.PointCloud(o3d.utility.Vector3dVector(points))
    return np.asarray(pc.cluster_dbscan(eps=eps, min_points=min_points, print_progress=False))


def lift(man: dict, frames: list[dict], masks_dir: Path) -> dict[str, tuple[np.ndarray, np.ndarray]]:
    """COCO class -> (points, scores), each frame's points thinned before they are pooled."""
    acc: dict[str, list] = {c: [] for c in COCO_CLASSES}
    for fr in frames:
        z = np.load(masks_dir / f"{fr['index']}.npz")
        if len(z["scores"]) == 0:
            continue
        depth = mf.depth_m(man, fr)
        m = unpack_masks(z["bits"], z["shape"])
        if m.shape[1:] != depth.shape:
            raise ValueError(f"frame {fr['index']}: masks {m.shape[1:]} against depth {depth.shape}")
        for cls, score, mask in zip(z["classes"], z["scores"], m):
            p = mf.backproject(depth, fr, mask)
            if len(p):
                acc[str(cls)].append(thin(p, np.full(len(p), float(score)), VOXEL_M))
    out = {}
    for c, parts in acc.items():
        if parts:
            out[c] = thin(np.concatenate([p for p, _ in parts]), np.concatenate([s for _, s in parts]), VOXEL_M)
    return out


def boxes_of(points_by_class: dict) -> list[dict]:
    out = []
    for c, (pts, sc) in points_by_class.items():
        lab = clusters(pts)
        for k in sorted(set(lab.tolist()) - {-1}):
            sel = lab == k
            out.append({"kind": COCO_CLASSES[c], "coco_class": c, "score": float(sc[sel].mean()), "points": int(sel.sum()),
                        "box": boxes.box_of_points(pts[sel])})
    return out


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--manifest", required=True)
    ap.add_argument("--frames-used", required=True)
    ap.add_argument("--masks", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--every", type=int, default=1, help="the frames the detector ran on: every Nth of frames_used, from the first")
    a = ap.parse_args(argv)
    man = mf.load(a.manifest)
    frames = select_frames(mf.frames_used(man, a.frames_used), a.every)
    det = json.loads((Path(a.masks).parent / "detect.json").read_text()) if (Path(a.masks).parent / "detect.json").exists() else {}
    out = {"format": FORMAT, "internal": True, "manifest": a.manifest,
           "manifest_sha256": hashlib.sha256(Path(a.manifest).read_bytes()).hexdigest(),
           "frames": len(frames), "every": a.every, "eps_m": EPS_M, "min_points": MIN_POINTS, "voxel_m": VOXEL_M,
           "scale": det.get("scale"), "min_size_test": det.get("min_size_test"),
           "weights_sha256": det.get("weights_sha256"), "boxes": boxes_of(lift(man, frames, Path(a.masks)))}
    Path(a.out).write_text(json.dumps(out, indent=1))
    print(f"{len(out['boxes'])} boxes from {len(frames)} frames -> {a.out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
