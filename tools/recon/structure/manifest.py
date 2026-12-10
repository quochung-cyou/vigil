"""RECON-EVAL's frame manifests ("vigil-recon-frames/1"), as the structure tools read them.

A manifest holds `T_eval_from_dataset` (4x4 row-major: dataset frame -> evaluation frame,
gravity-aligned, floor at z = 0) and `frames[]`: index, t, depth (path), depth_scale (units per
metre), rgb (path), width, height, fx, fy, cx, cy, and T_eval_cam (4x4 row-major, camera ->
evaluation frame, OpenCV camera: x right, y down, z forward). Relative paths are taken from the
manifest's own directory. `frames_used.json` (beside each run) names the frames the product used.

numpy and Pillow only (it also runs in venv-detectron).
"""
from __future__ import annotations

import json
from pathlib import Path

import numpy as np

FORMAT = "vigil-recon-frames/1"
MAX_DEPTH_M = 3.0  # the product's MAX_DEPTH_M; "the baselines get the same 3 m limit"


def mat4(v) -> np.ndarray:
    m = np.asarray(v, dtype=float)
    m = m.reshape(4, 4) if m.size == 16 else m
    if m.shape != (4, 4) or not np.allclose(m[3], [0, 0, 0, 1]):
        raise ValueError(f"not a 4x4 rigid transform: {v!r}")
    return m


def load(path: str | Path) -> dict:
    path = Path(path)
    man = json.loads(path.read_text())
    if man.get("format") != FORMAT:
        raise ValueError(f"{path}: format {man.get('format')!r}, expected {FORMAT!r}")
    man["_dir"] = str(path.resolve().parent)
    man["T_eval_from_dataset"] = mat4(man["T_eval_from_dataset"])
    for fr in man["frames"]:
        fr["T_eval_cam"] = mat4(fr["T_eval_cam"])
        fr["_dir"] = man["_dir"]
    return man


def resolve(obj: dict, p: str) -> Path:
    """A manifest's (or a frame's) path, relative paths from the manifest's directory."""
    q = Path(p)
    return q if q.is_absolute() else Path(obj["_dir"]) / q


def frame_indices(used) -> list[int]:
    """The frame indices of a frames_used.json: a list of indices, or {"frames"|"indices": [...]}
    whose items are indices or objects with "index"."""
    if isinstance(used, dict):
        used = used.get("frames", used.get("indices"))
    if not isinstance(used, list):
        raise ValueError("frames_used: no list of frames")
    return [int(u["index"]) if isinstance(u, dict) else int(u) for u in used]


def frames_used(man: dict, path: str | Path) -> list[dict]:
    """The frames a run used. frames_used.json is either a manifest of its own (RECON-EVAL writes
    the used frames as one: then its frames, with their own paths and poses, are the ones) or a
    list of indices into `man`."""
    used = json.loads(Path(path).read_text())
    if isinstance(used, dict) and used.get("format") == FORMAT:
        return load(path)["frames"]
    by_index = {fr["index"]: fr for fr in man["frames"]}
    idx = frame_indices(used)
    missing = [i for i in idx if i not in by_index]
    if missing:
        raise ValueError(f"frames_used names {len(missing)} frames not in the manifest (first {missing[0]})")
    return [by_index[i] for i in idx]


def depth_m(man: dict, fr: dict) -> np.ndarray:
    """The frame's depth in metres (float32), 0 where there is none or beyond MAX_DEPTH_M."""
    from PIL import Image

    d = np.asarray(Image.open(resolve(fr, fr["depth"]))).astype(np.float32) / float(fr["depth_scale"])
    d[~np.isfinite(d) | (d <= 0) | (d > MAX_DEPTH_M)] = 0.0
    return d


def backproject(depth: np.ndarray, fr: dict, mask: np.ndarray | None = None) -> np.ndarray:
    """Evaluation-frame points of the pixels with depth (and in `mask`): the pinhole model with
    OpenCV's convention (integer pixel coordinates are pixel centres, as cx, cy are)."""
    valid = depth > 0
    if mask is not None:
        valid &= mask
    v, u = np.nonzero(valid)
    z = depth[v, u].astype(float)
    cam = np.stack([(u - fr["cx"]) * z / fr["fx"], (v - fr["cy"]) * z / fr["fy"], z, np.ones_like(z)])
    return (fr["T_eval_cam"] @ cam)[:3].T


def camera_centre(fr: dict) -> np.ndarray:
    return fr["T_eval_cam"][:3, 3].copy()
