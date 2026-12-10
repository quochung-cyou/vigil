"""ATE and RPE of an estimated trajectory against the ground truth, with evo's Python API.

- Association: each estimated pose belongs to the frame whose system stamp it carries; frames
  are associated with ground-truth poses by the dataset's key, by evo's nearest-time association
  within TUM's 0.02 s (tum-tools, --max_difference default). ICL-NUIM and Replica are keyed by
  frame number, so there the association is exact.
- ATE (Sturm et al., IROS 2012): the estimate is aligned to the ground truth by the least-squares
  rigid transform of the associated positions (Horn's closed form; evo's Umeyama without scale,
  as tum-tools' "align ... using singular value decomposition"), and the error is the distance
  between associated positions: RMSE, mean, median, std, min, max.
- RPE (same paper): E_i = (Q_i^-1 Q_j)^-1 (P_i^-1 P_j) for every associated pose i and the pose j
  one step Delta later (tum-tools: --fixed_delta, --delta 1 s), every i (all pairs, overlapping),
  j the pose closest to key_i + Delta and accepted within 10 % of Delta (evo's own rel_delta_tol
  default); translational error |trans(E_i)| in m, rotational |angle(E_i)| in degrees. evo's
  RPE takes Delta in frames, metres or radians only, so the pairs are chosen here and each E_i is
  evo's RPE.rpe_base.
- Coverage (G2): a sequence on which the system gives no pose for more than 10 % of its frames is
  excluded and not scored.
"""

from __future__ import annotations

import copy
import re
from dataclasses import dataclass
from pathlib import Path

import numpy as np
from evo.core import lie_algebra, metrics, sync
from evo.core.trajectory import PoseTrajectory3D
from evo.tools import file_interface

from conventions import MAX_DIFFERENCE_S
from datasets import Frame, write_tum_poses

MAX_MISSING_SHARE = 0.10  # pre-registration G2: "no pose for more than 10 % of the frames [D]"
RPE_REL_TOL = 0.1  # evo's RPE default rel_delta_tol
STAMP_TOL_S = 1e-3  # an estimated stamp names a frame if within 1 ms of its stamp (frames are >= 33 ms apart)


@dataclass
class Estimate:
    frame_index: list[int]
    keys: np.ndarray
    poses: list[np.ndarray]
    unmatched: int  # estimated poses whose stamp names no frame


def read_estimate(path: Path) -> PoseTrajectory3D:
    return file_interface.read_tum_trajectory_file(str(path))


def to_frames(traj: PoseTrajectory3D, frames: list[Frame]) -> Estimate:
    """Map each estimated pose to its frame by stamp; one pose per frame (the first wins)."""
    stamps = np.array([f.stamp for f in frames])
    order = np.argsort(stamps)
    s_sorted = stamps[order]
    seen, idx, keys, poses, unmatched = set(), [], [], [], 0
    for t, p in zip(traj.timestamps, traj.poses_se3):
        j = int(np.searchsorted(s_sorted, t))
        best = None
        for c in (j - 1, j):
            if 0 <= c < len(s_sorted) and abs(s_sorted[c] - t) <= STAMP_TOL_S:
                if best is None or abs(s_sorted[c] - t) < abs(s_sorted[best] - t):
                    best = c
        if best is None:
            unmatched += 1
            continue
        f = frames[int(order[best])]
        if f.index in seen:
            continue
        seen.add(f.index)
        idx.append(f.index)
        keys.append(f.gt_key)
        poses.append(np.array(p))
    o = np.argsort(keys)
    return Estimate([idx[i] for i in o], np.array(keys)[o] if keys else np.array([]), [poses[i] for i in o], unmatched)


def coverage(est: Estimate, frames: list[Frame]) -> dict:
    n = len(frames)
    k = len(est.frame_index)
    missing = 1.0 - k / n if n else 1.0
    return {
        "frames_total": n,
        "frames_with_pose": k,
        "missing_share": missing,
        "excluded": missing > MAX_MISSING_SHARE,
        "rule": f"excluded (not scored) if more than {MAX_MISSING_SHARE:.0%} of the frames have no pose (pre-registration G2)",
        "estimated_poses_without_frame": est.unmatched,
    }


def trajectory(keys, poses) -> PoseTrajectory3D:
    return PoseTrajectory3D(poses_se3=[np.array(p) for p in poses], timestamps=np.array(keys, dtype=float))


def stats(x: np.ndarray) -> dict:
    return {"rmse": float(np.sqrt(np.mean(x ** 2))), "mean": float(np.mean(x)), "median": float(np.median(x)),
            "std": float(np.std(x)), "min": float(np.min(x)), "max": float(np.max(x)), "n": int(x.size)}


def rpe_pairs(keys: np.ndarray, delta: float, rel_tol: float = RPE_REL_TOL) -> list[tuple[int, int]]:
    """(i, j): j the key closest to key_i + delta, within rel_tol * delta; none for an i whose
    key_i + delta lies past the last key (that interval would be cut short)."""
    out = []
    for i, k in enumerate(keys):
        target = k + delta
        if target > keys[-1]:
            break
        j = int(np.searchsorted(keys, target))
        best = None
        for c in (j - 1, j):
            if i < c < len(keys) and abs(keys[c] - target) <= rel_tol * delta:
                if best is None or abs(keys[c] - target) < abs(keys[best] - target):
                    best = c
        if best is not None:
            out.append((i, best))
    return out


def rpe(ref: PoseTrajectory3D, est: PoseTrajectory3D, delta: float) -> dict:
    pairs = rpe_pairs(ref.timestamps, delta)
    q, p = ref.poses_se3, est.poses_se3
    e = [metrics.RPE.rpe_base(q[i], q[j], p[i], p[j]) for i, j in pairs]
    trans = np.array([np.linalg.norm(m[:3, 3]) for m in e])
    rot = np.array([abs(lie_algebra.so3_log_angle(m[:3, :3], True)) for m in e])
    return {"pairs": len(pairs), "translation_m": stats(trans) if len(e) else None,
            "rotation_deg": stats(rot) if len(e) else None}


def score(est: Estimate, gt: dict[float, np.ndarray], rpe_delta: float) -> tuple[dict, list[tuple[float, np.ndarray]]]:
    """ATE and RPE; returns the metrics and the aligned estimate at the associated keys."""
    gkeys = np.array(sorted(gt))
    ref = trajectory(gkeys, [gt[k] for k in gkeys])
    e = trajectory(est.keys, est.poses)
    ref_s, est_s = sync.associate_trajectories(ref, e, max_diff=MAX_DIFFERENCE_S)
    raw_s = copy.deepcopy(est_s)
    r, t, s = est_s.align(ref_s, correct_scale=False)
    ape = metrics.APE(metrics.PoseRelation.translation_part)
    ape.process_data((ref_s, est_s))
    rpe_raw = rpe(ref_s, raw_s, rpe_delta)
    rpe_aligned = rpe(ref_s, est_s, rpe_delta)
    # RPE is invariant to the alignment (a fixed world transform); both are computed as a check.
    if rpe_raw["translation_m"] and abs(rpe_raw["translation_m"]["rmse"] - rpe_aligned["translation_m"]["rmse"]) > 1e-6:
        raise AssertionError("RPE changed under a rigid world transform")
    m = {
        "associated_poses": int(ref_s.num_poses),
        "alignment": {"method": "Horn/Umeyama SE(3), no scale (evo PoseTrajectory3D.align, correct_scale=False)",
                      "rotation": np.asarray(r).tolist(), "translation": np.asarray(t).tolist(), "scale": float(s)},
        "ate_m": stats(ape.error),
        "rpe": {"delta": rpe_delta, **rpe_raw},
    }
    aligned = list(zip(est_s.timestamps.tolist(), [np.array(p) for p in est_s.poses_se3]))
    return m, aligned


def write_aligned(path: Path, aligned: list[tuple[float, np.ndarray]], key_kind: str) -> None:
    write_tum_poses(path, aligned, f"estimate aligned to the ground truth (SE(3), no scale), T_wc in the dataset's "
                                   f"frame; first column: {key_kind}")


RMSE_LINE = re.compile(r"^\s*(\w+)=\s*(-?[\d.eE+-]+)\s*$")


def read_rtabmap_rmse(path: Path) -> dict[str, float]:
    """rtabmap-rgbd_dataset's <name>_rmse.txt ("  translational_rmse=   0.012345" lines)."""
    out = {}
    for line in path.read_text().splitlines():
        m = RMSE_LINE.match(line)
        if m:
            out[m.group(1)] = float(m.group(2))
    return out
