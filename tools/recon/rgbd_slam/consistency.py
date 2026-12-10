"""Convention check on the data: do the ground-truth poses and the depth images agree?

For pairs of frames (a, b), the depth of frame a is back-projected with the pinhole model,
moved into frame b by the ground-truth poses, projected into b, and compared with b's own depth.
Under the right conventions (the sign of fy, whether a pose is camera-to-world, which pose belongs
to which image) the two depths agree up to the sensor noise; under a wrong one they do not. Each
hypothesis is scored by the median absolute depth residual over every pixel that lands in b, and
by the share of pixels that land at all.

This uses only the dataset itself (depth and ground truth), no system output: it checks the
readers, not a SLAM result.
"""

from __future__ import annotations

from dataclasses import dataclass

import numpy as np
from PIL import Image

from conventions import Intrinsics


def load_depth_m(path, per_metre: float) -> np.ndarray:
    """A 16-bit depth PNG in metres (0 = no data)."""
    with Image.open(path) as im:
        a = np.asarray(im)
    if a.dtype not in (np.uint16, np.int32, np.int64) or a.ndim != 2:
        raise ValueError(f"{path}: not a single-channel 16-bit depth image ({im.mode}, {a.dtype}, {a.shape})")
    return a.astype(np.float64) / per_metre


def reproject(depth_a: np.ndarray, depth_b: np.ndarray, k: Intrinsics, t_a: np.ndarray, t_b: np.ndarray,
              step: int = 8) -> tuple[np.ndarray, int, int]:
    """Residuals |z predicted from a - z measured in b| (m), the number of valid pixels of a sampled,
    and how many of them landed on a valid pixel of b. t_a, t_b: camera-to-world."""
    h, w = depth_a.shape
    v, u = np.mgrid[step // 2:h:step, step // 2:w:step]
    z = depth_a[v, u]
    ok = z > 0
    u, v, z = u[ok].astype(float), v[ok].astype(float), z[ok]
    n_valid = z.size
    pc = np.stack([(u - k.cx) * z / k.fx, (v - k.cy) * z / k.fy, z, np.ones_like(z)])
    pb = np.linalg.inv(t_b) @ (t_a @ pc)
    front = pb[2] > 1e-3
    pb = pb[:, front]
    ub = np.rint(k.fx * pb[0] / pb[2] + k.cx).astype(int)
    vb = np.rint(k.fy * pb[1] / pb[2] + k.cy).astype(int)
    inside = (ub >= 0) & (ub < w) & (vb >= 0) & (vb < h)
    zb = np.zeros(inside.sum())
    zb[:] = depth_b[vb[inside], ub[inside]]
    seen = zb > 0
    res = np.abs(pb[2][inside][seen] - zb[seen])
    return res, n_valid, int(seen.sum())


@dataclass(frozen=True)
class Hypothesis:
    fy_sign: int  # +1: fy as given positive (OpenCV, y down); -1: negative fy
    pose: str  # "c2w" (as read) or "w2c" (the inverse)
    offset: int  # ground-truth key of frame i is i + offset (index-keyed data)

    def label(self) -> str:
        return f"fy{'+' if self.fy_sign > 0 else '-'} {self.pose} offset {self.offset:+d}"


def score(pairs, depth_of, gt, key_of, k: Intrinsics, hyps: list[Hypothesis], step: int = 8) -> list[dict]:
    """pairs: [(frame a, frame b)]; depth_of(frame) -> metres; gt: key -> T_wc as read;
    key_of(frame, offset) -> gt key. Returns one row per hypothesis, best (lowest median) first."""
    rows = []
    cache = {}
    for h in hyps:
        kh = Intrinsics(k.width, k.height, k.fx, abs(k.fy) * h.fy_sign, k.cx, k.cy)
        res_all, n_valid, n_seen, n_pairs = [], 0, 0, 0
        for a, b in pairs:
            ka, kb = key_of(a, h.offset), key_of(b, h.offset)
            if ka not in gt or kb not in gt:
                continue
            ta, tb = gt[ka], gt[kb]
            if h.pose == "w2c":
                ta, tb = np.linalg.inv(ta), np.linalg.inv(tb)
            for f in (a, b):
                if f not in cache:
                    cache[f] = depth_of(f)
            r, nv, ns = reproject(cache[a], cache[b], kh, ta, tb, step)
            res_all.append(r)
            n_valid += nv
            n_seen += ns
            n_pairs += 1
        r = np.concatenate(res_all) if res_all else np.array([])
        rows.append({
            "hypothesis": h.label(),
            "fy_sign": h.fy_sign,
            "pose": h.pose,
            "offset": h.offset,
            "pairs": n_pairs,
            "median_residual_m": float(np.median(r)) if r.size else None,
            "share_within_2cm": float(np.mean(r < 0.02)) if r.size else None,
            "share_landing": n_seen / n_valid if n_valid else None,
        })
    rows.sort(key=lambda x: (x["median_residual_m"] is None, x["median_residual_m"] if x["median_residual_m"] is not None else 0))
    return rows


def hypotheses(index_keyed: bool) -> list[Hypothesis]:
    offsets = (-2, -1, 0, 1, 2) if index_keyed else (0,)
    return [Hypothesis(s, p, o) for s in (1, -1) for p in ("c2w", "w2c") for o in offsets]


def pick_pairs(n_frames: int, n_pairs: int = 24, gap: int = 15) -> list[tuple[int, int]]:
    """n_pairs frame-index pairs (i, i + gap), evenly spread over the sequence [D: 24 pairs, 15 frames apart]."""
    starts = np.linspace(3, max(3, n_frames - gap - 4), n_pairs).round().astype(int)
    return [(int(s), int(s + gap)) for s in starts if s + gap < n_frames]
