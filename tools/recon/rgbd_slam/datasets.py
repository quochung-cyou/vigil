"""Readers: one frame list and one ground truth per sequence, for every system the same.

A frame is one (colour, depth) pair a system is given, in order. Its `stamp` is the time the
systems see (TUM: the colour image's own timestamp; ICL-NUIM and Replica, which are indexed by
frame: STAMP_BASE_S + index / rate_hz), and its `gt_key` the key of its ground-truth pose in the
dataset's own file (TUM: the colour timestamp, associated with the ground truth by time later;
ICL-NUIM and Replica: the frame number plus the dataset's offset).

The downloads are untrusted: these readers only parse text and list files; nothing is executed.
"""

from __future__ import annotations

import json
import re
from dataclasses import dataclass
from pathlib import Path

import numpy as np

from conventions import MAX_DIFFERENCE_S, STAMP_BASE_S, DatasetSpec, spec, to_optical


@dataclass(frozen=True)
class Frame:
    index: int
    stamp: float
    gt_key: float
    rgb: Path
    depth: Path


@dataclass(frozen=True)
class Sequence:
    dataset: str
    name: str
    root: Path  # directory holding the images
    gt_path: Path
    archive: str  # the FETCH.json entry the images came from
    gt_file: str  # the FETCH.json entry of the ground truth ("" when it is inside the archive)
    alt_gt_path: Path | None = None  # a second ground-truth file of the same poses, scored beside it
    alt_gt_file: str = ""


# --------------------------------------------------------------------------------------------
# Locating the extracted sequences (fetch.py extract: data/<dataset>/extracted/<archive stem>/).
# --------------------------------------------------------------------------------------------


def _one(found: list[Path], what: str) -> Path:
    if len(found) != 1:
        raise SystemExit(f"expected exactly one {what}, found {len(found)}: {[str(f) for f in found][:5]}")
    return found[0]


def locate(data: Path, dataset: str, sequence: str) -> Sequence:
    ds = spec(dataset)
    if sequence not in ds.sequences:
        raise SystemExit(f"{dataset} has no sequence {sequence!r}; known: {', '.join(ds.sequences)}")
    base = data / ds.key
    if dataset == "icl":
        # The ground truth is the sequence's own livingRoom<k>n.gt.freiburg inside its archive
        # (RECON-EVAL, 2026-11-14); the separately downloaded livingRoom<k>.gt.freiburg the
        # pre-registration lists is scored beside it (alt_gt_path).
        k = int(sequence[2:])
        stem = f"living_room_traj{k}n_frei_png"
        root = _one([p.parent for p in (base / "extracted" / stem).glob("**/associations.txt")], f"{stem}/**/associations.txt")
        return Sequence(dataset, sequence, root, root / f"livingRoom{k}n.gt.freiburg", f"{stem}.tar.gz", "",
                        base / f"livingRoom{k}.gt.freiburg", f"livingRoom{k}.gt.freiburg")
    if dataset == "tum":
        stem = f"rgbd_dataset_freiburg2_{sequence}"
        root = _one([p.parent for p in (base / "extracted" / stem).glob("**/rgb.txt")], f"{stem}/**/rgb.txt")
        return Sequence(dataset, sequence, root, root / "groundtruth.txt", f"{stem}.tgz", "")
    if dataset == "replica-renders":
        root = _one([p.parent for p in (base / "extracted" / "Replica").glob(f"**/{sequence}/traj.txt")], f"Replica/**/{sequence}/traj.txt")
        return Sequence(dataset, sequence, root, root / "traj.txt", "Replica.zip", "")
    raise SystemExit(f"no reader for {dataset}")


def fetch_record(data: Path, seq: Sequence) -> dict:
    """The sha256 (and URL) of the downloaded files this sequence's inputs come from."""
    rec = json.loads((data / spec(seq.dataset).key / "FETCH.json").read_text())
    out = {"archive": {seq.archive: rec["files"][seq.archive]}}
    if seq.gt_file:
        out["ground_truth"] = {seq.gt_file: rec["files"][seq.gt_file]}
    if seq.alt_gt_file:
        out["alt_ground_truth"] = {seq.alt_gt_file: rec["files"][seq.alt_gt_file]}
    return out


# --------------------------------------------------------------------------------------------
# Text formats.
# --------------------------------------------------------------------------------------------


def read_stamped_list(path: Path) -> list[tuple[float, list[str]]]:
    """TUM's 'timestamp data...' lists (rgb.txt, depth.txt, groundtruth.txt); '#' lines are comments."""
    out = []
    for line in path.read_text().splitlines():
        parts = line.replace(",", " ").replace("\t", " ").split()
        if not parts or parts[0].startswith("#"):
            continue
        if len(parts) < 2:
            continue
        out.append((float(parts[0]), parts[1:]))
    return out


def associate(first: list[float], second: list[float], max_difference: float = MAX_DIFFERENCE_S,
              offset: float = 0.0) -> list[tuple[float, float]]:
    """TUM's associate.py (as in matlabbe's copy that RTAB-Map's tool names): every pair closer than
    max_difference (strictly) is a candidate; candidates are taken greedily, smallest difference
    first, each stamp used once; the matches are returned sorted. A sorted sweep replaces the
    original's all-pairs product; the result is the same."""
    a = sorted(first)
    b = sorted(second)
    cands = []
    j0 = 0
    for x in a:
        while j0 < len(b) and b[j0] + offset <= x - max_difference:
            j0 += 1
        j = j0
        while j < len(b) and b[j] + offset < x + max_difference:
            d = abs(x - (b[j] + offset))
            if d < max_difference:
                cands.append((d, x, b[j]))
            j += 1
    cands.sort()
    used_a, used_b, matches = set(), set(), []
    for _, x, y in cands:
        if x not in used_a and y not in used_b:
            used_a.add(x)
            used_b.add(y)
            matches.append((x, y))
    matches.sort()
    return matches


def quat_to_rot(qx: float, qy: float, qz: float, qw: float) -> np.ndarray:
    q = np.array([qw, qx, qy, qz], dtype=float)
    q /= np.linalg.norm(q)
    w, x, y, z = q
    return np.array([
        [1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w)],
        [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w)],
        [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y)],
    ])


def rot_to_quat(r: np.ndarray) -> tuple[float, float, float, float]:
    """(qx, qy, qz, qw) with qw >= 0, from a rotation matrix (Shepperd's method)."""
    m = r
    tr = m[0, 0] + m[1, 1] + m[2, 2]
    if tr > 0:
        s = 2.0 * np.sqrt(tr + 1.0)
        w, x, y, z = 0.25 * s, (m[2, 1] - m[1, 2]) / s, (m[0, 2] - m[2, 0]) / s, (m[1, 0] - m[0, 1]) / s
    elif m[0, 0] > m[1, 1] and m[0, 0] > m[2, 2]:
        s = 2.0 * np.sqrt(1.0 + m[0, 0] - m[1, 1] - m[2, 2])
        w, x, y, z = (m[2, 1] - m[1, 2]) / s, 0.25 * s, (m[0, 1] + m[1, 0]) / s, (m[0, 2] + m[2, 0]) / s
    elif m[1, 1] > m[2, 2]:
        s = 2.0 * np.sqrt(1.0 + m[1, 1] - m[0, 0] - m[2, 2])
        w, x, y, z = (m[0, 2] - m[2, 0]) / s, (m[0, 1] + m[1, 0]) / s, 0.25 * s, (m[1, 2] + m[2, 1]) / s
    else:
        s = 2.0 * np.sqrt(1.0 + m[2, 2] - m[0, 0] - m[1, 1])
        w, x, y, z = (m[1, 0] - m[0, 1]) / s, (m[0, 2] + m[2, 0]) / s, (m[1, 2] + m[2, 1]) / s, 0.25 * s
    q = np.array([x, y, z, w])
    q /= np.linalg.norm(q)
    if q[3] < 0:
        q = -q
    return float(q[0]), float(q[1]), float(q[2]), float(q[3])


def read_tum_poses(path: Path) -> dict[float, np.ndarray]:
    """'timestamp tx ty tz qx qy qz qw' lines (tum-file-formats) as 4x4 T_wc, by timestamp."""
    out = {}
    for stamp, vals in read_stamped_list(path):
        if len(vals) != 7:
            raise ValueError(f"{path}: a pose line needs 8 numbers, got {len(vals) + 1}")
        tx, ty, tz, qx, qy, qz, qw = map(float, vals)
        t = np.eye(4)
        t[:3, :3] = quat_to_rot(qx, qy, qz, qw)
        t[:3, 3] = (tx, ty, tz)
        out[stamp] = t
    return out


def read_replica_traj(path: Path) -> dict[float, np.ndarray]:
    """traj.txt of the NICE-SLAM Replica renders: line i is frame i's camera-to-world, 16 numbers
    row-major (nice-slam-loader: reshape(4, 4))."""
    out = {}
    lines = [ln for ln in path.read_text().splitlines() if ln.strip()]
    for i, line in enumerate(lines):
        v = np.array(list(map(float, line.split())))
        if v.size != 16:
            raise ValueError(f"{path}:{i + 1}: expected 16 numbers, got {v.size}")
        t = v.reshape(4, 4)
        if not np.allclose(t[3], (0, 0, 0, 1), atol=1e-9):
            raise ValueError(f"{path}:{i + 1}: last row is not 0 0 0 1")
        out[float(i)] = t
    return out


def write_tum_poses(path: Path, poses: list[tuple[float, np.ndarray]], header: str = "") -> None:
    lines = [f"# {header}"] if header else []
    for stamp, t in poses:
        qx, qy, qz, qw = rot_to_quat(t[:3, :3])
        lines.append(f"{stamp:.6f} {t[0, 3]:.9f} {t[1, 3]:.9f} {t[2, 3]:.9f} {qx:.9f} {qy:.9f} {qz:.9f} {qw:.9f}")
    path.write_text("\n".join(lines) + "\n")


# --------------------------------------------------------------------------------------------
# Frames and ground truth per dataset.
# --------------------------------------------------------------------------------------------


def index_stamp(ds: DatasetSpec, index: int) -> float:
    return STAMP_BASE_S + index / ds.rate_hz


def frames(seq: Sequence) -> list[Frame]:
    ds = spec(seq.dataset)
    if seq.dataset == "icl":
        # associations.txt: "<t> depth/<t>.png <t> rgb/<t>.png" (depth first).
        out = []
        for line in (seq.root / "associations.txt").read_text().splitlines():
            parts = line.split()
            if not parts:
                continue
            if len(parts) != 4 or not parts[1].startswith("depth/") or not parts[3].startswith("rgb/"):
                raise ValueError(f"unexpected associations.txt line {line!r}")
            i = int(float(parts[0]))
            if float(parts[0]) != i or float(parts[2]) != i:
                raise ValueError(f"associations.txt stamps are not one frame number: {line!r}")
            out.append(Frame(i, index_stamp(ds, i), float(i + ds.gt_index_offset), seq.root / parts[3], seq.root / parts[1]))
        out.sort(key=lambda f: f.index)
        if [f.index for f in out] != list(range(len(out))):
            raise ValueError("ICL-NUIM frame numbers are not 0..N-1")
        return out
    if seq.dataset == "tum":
        rgb = dict(read_stamped_list(seq.root / "rgb.txt"))
        dep = dict(read_stamped_list(seq.root / "depth.txt"))
        pairs = associate(list(rgb), list(dep))
        if any(b2 <= b1 for (_, b1), (_, b2) in zip(pairs, pairs[1:])):
            raise ValueError("associated depth stamps are not increasing with the colour stamps")
        return [Frame(i, a, a, seq.root / rgb[a][0], seq.root / dep[b][0]) for i, (a, b) in enumerate(pairs)]
    if seq.dataset == "replica-renders":
        res = seq.root / "results"
        col = sorted(res.glob("frame*.jpg"))
        dep = sorted(res.glob("depth*.png"))
        if len(col) != len(dep) or not col:
            raise ValueError(f"{res}: {len(col)} colour and {len(dep)} depth images")
        out = []
        for i, (c, d) in enumerate(zip(col, dep)):
            nc, nd = re.fullmatch(r"frame(\d+)\.jpg", c.name), re.fullmatch(r"depth(\d+)\.png", d.name)
            if not nc or not nd or int(nc.group(1)) != i or int(nd.group(1)) != i:
                raise ValueError(f"{c.name}/{d.name} is not frame {i}")
            out.append(Frame(i, index_stamp(ds, i), float(i + ds.gt_index_offset), c, d))
        return out
    raise SystemExit(f"no reader for {seq.dataset}")


def read_gt_raw(seq: Sequence, path: Path | None = None) -> dict[float, np.ndarray]:
    """The ground-truth poses as the file holds them, by the dataset's own key."""
    path = path or seq.gt_path
    return read_replica_traj(path) if seq.dataset == "replica-renders" else read_tum_poses(path)


def ground_truth(seq: Sequence, path: Path | None = None) -> dict[float, np.ndarray]:
    """The ground-truth T_wc of the right-handed optical frame, by the dataset's own key (from seq.gt_path,
    or from `path`, a second file of the same poses)."""
    ds = spec(seq.dataset)
    raw = read_gt_raw(seq, path)
    return {k: to_optical(ds, t) for k, t in raw.items()}


def truncate(fr: list[Frame], prefix: int | None) -> list[Frame]:
    return fr if prefix is None else fr[:prefix]
