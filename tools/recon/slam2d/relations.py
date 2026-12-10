"""Kümmerle et al.'s relation error for a 2-D SLAM trajectory: gate T1's one scorer.

R. Kümmerle, B. Steder, C. Dornhege, M. Ruhnke, G. Grisetti, C. Stachniss and
A. Kleiner, "On measuring the accuracy of SLAM algorithms", Autonomous Robots
27(4), 2009. As pre-registered (docs/results/recon_eval_preregistration.md, T1):

- for each relation (t1, t2, δ*) of the benchmark's .relations file, δ is the
  system's relative pose between its poses nearest t1 and t2: δ = x1⁻¹ ⊕ x2;
- the error is δ ⊖ δ* = δ*⁻¹ ⊕ δ (⊖ the inverse of the motion composition ⊕,
  Lu and Milios); the translational error is the length of its translation,
  the rotational error the absolute angle of its rotation;
- reported: mean and standard deviation of each, and the squared-error means.

The pose lookup is the benchmark's own tool's, metricEvaluator
(ais.informatik.uni-freiburg.de/slamevaluation/software.php, metricEvaluator.cpp
`calcSlamRelationPoint`): the trajectory pose nearest in time (the first of equals,
in file order) if it is within 0.1 s (`g_MaxTimeRelationToSlam = 0.1`, `nearest <=`);
otherwise that pose corrected by the odometry between the two times ("Optionally you
can pass a logfile containing odometry data (as CARMEN ODOM), that will be used to
correct SLAM positions, when no corresponding timestamp is found within 0.1s of a
relation", software.php): the odometry poses nearest each time, from the log's ODOM
messages, or its laser messages' odometry poses when it has none, as the tool does
("no odometry found in odometry log - using FLASER"). Every endpoint corrected so is
counted in the output.

In SE(2) the length of δ*⁻¹ ⊕ δ's translation is |t − t*| and its angle θ − θ*, which
is exactly metricEvaluator's difference of the two relations' parameter vectors
(`delta = slamCV - realCV`, angles normalised), so this scorer and that tool agree by
construction. `--convention cartographer` uses δ ⊕ δ*⁻¹ instead, the form of
Cartographer's own relations tool (cartographer/ground_truth/
compute_relations_metrics_main.cc: `(pose1.inverse() * pose2) * expected.inverse()`),
and `--lookup interpolate` that tool's pose lookup (linear between the two
trajectory poses around a time, the first or last pose outside the trajectory);
both are for the cross-check only.

Inputs: a TUM trajectory (`t x y z qx qy qz qw`), the .relations file
(`t1 t2 x y z roll pitch yaw`), and the log as vigil_slam_log export writes it
(JSON lines; its laser and ODOM messages give the odometry).

    python -I relations.py --relations aces.relations --trajectory aces.tum \
        --log-export aces.export.jsonl [--convention kummerle] [--lookup nearest] \
        [--out result.json] [--errors per_relation.tsv]
"""

from __future__ import annotations

import argparse
import hashlib
import json
import math
import sys
from dataclasses import dataclass

import numpy as np

MAX_DT_S = 0.1  # metricEvaluator's g_MaxTimeRelationToSlam
SPLIT_S = 2.0  # [D] the diagnostic split of relations by time gap (see score)


def wrap(a):
    """Angle(s) to [-π, π)."""
    return (np.asarray(a, dtype=float) + math.pi) % (2.0 * math.pi) - math.pi


def compose(a, b):
    """a ⊕ b for SE(2) poses as (..., 3) arrays [x, y, θ]."""
    a, b = np.asarray(a, dtype=float), np.asarray(b, dtype=float)
    c, s = np.cos(a[..., 2]), np.sin(a[..., 2])
    return np.stack([a[..., 0] + c * b[..., 0] - s * b[..., 1], a[..., 1] + s * b[..., 0] + c * b[..., 1], wrap(a[..., 2] + b[..., 2])], axis=-1)


def inverse(a):
    a = np.asarray(a, dtype=float)
    c, s = np.cos(a[..., 2]), np.sin(a[..., 2])
    return np.stack([-(c * a[..., 0] + s * a[..., 1]), s * a[..., 0] - c * a[..., 1], wrap(-a[..., 2])], axis=-1)


def between(a, b):
    """a⁻¹ ⊕ b: b in a's frame."""
    return compose(inverse(a), b)


def sha256(path: str) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


@dataclass
class Trajectory:
    t: np.ndarray  # (n,)
    pose: np.ndarray  # (n, 3)


def read_tum(path: str) -> Trajectory:
    """TUM `t x y z qx qy qz qw` lines (# comments allowed) as planar poses."""
    rows = []
    with open(path) as f:
        for i, line in enumerate(f, 1):
            w = line.split()
            if not w or w[0].startswith("#"):
                continue
            if len(w) != 8:
                raise ValueError(f"{path}:{i}: a TUM line has 8 fields, this one {len(w)}")
            t, x, y, _z, qx, qy, qz, qw = map(float, w)
            yaw = math.atan2(2.0 * (qw * qz + qx * qy), 1.0 - 2.0 * (qy * qy + qz * qz))
            rows.append((t, x, y, yaw))
    if not rows:
        raise ValueError(f"{path}: no poses")
    a = np.array(rows)
    return Trajectory(a[:, 0], a[:, 1:4])


@dataclass
class Relation:
    t1: float
    t2: float
    delta: np.ndarray  # [x, y, yaw]


def read_relations(path: str) -> list[Relation]:
    """`t1 t2 x y z roll pitch yaw` lines (software.php's format); z, roll, pitch must be 0 here."""
    out = []
    with open(path) as f:
        for i, line in enumerate(f, 1):
            w = line.split()
            if not w or w[0].startswith("#"):
                continue
            if len(w) != 8:
                raise ValueError(f"{path}:{i}: a relation has 8 fields, this one {len(w)}")
            t1, t2, x, y, z, roll, pitch, yaw = map(float, w)
            if max(abs(z), abs(roll), abs(pitch)) > 1e-9:
                raise ValueError(f"{path}:{i}: not a planar relation (z {z}, roll {roll}, pitch {pitch})")
            out.append(Relation(t1, t2, np.array([x, y, yaw])))
    return out


def read_export_odometry(path: str, laser_only: bool = False) -> tuple[Trajectory, str]:
    """The odometry metricEvaluator would read from the raw log: its ODOM messages if it has any,
    else its laser messages' odometry poses. From vigil_slam_log export's JSON lines.
    `laser_only`: the laser messages' odometry poses (the odometry every system was fed), the
    odometry-only reference trajectory."""
    odom, laser = [], []
    with open(path) as f:
        header = json.loads(f.readline())
        if header.get("format") != "vigil-slamlog-export/1":
            raise ValueError(f"{path}: not a vigil_slam_log export (format {header.get('format')!r})")
        for line in f:
            m = json.loads(line)
            if m["kind"] == "odom":
                odom.append([m["t"], *m["pose"]])
            elif m["kind"] == "laser":
                laser.append([m["t"], *m["robot"]])
    rows, source = (odom, "ODOM") if odom and not laser_only else (laser, f"{header.get('laser_tag', 'laser')} odometry poses")
    a = np.array(rows)
    return Trajectory(a[:, 0], a[:, 1:4]), source


def nearest_index(t: np.ndarray, ts: float) -> int:
    """metricEvaluator's nearest: the first entry (file order) with the smallest |t − ts|."""
    return int(np.argmin(np.abs(t - ts)))


@dataclass
class Lookup:
    pose: np.ndarray
    dt: float  # |time of the trajectory pose used − ts|
    corrected: bool  # moved along odometry (no trajectory pose within MAX_DT_S)


def pose_nearest(traj: Trajectory, odo: Trajectory | None, ts: float) -> Lookup:
    """metricEvaluator calcSlamRelationPoint."""
    k = nearest_index(traj.t, ts)
    dt = abs(traj.t[k] - ts)
    if dt <= MAX_DT_S or odo is None:
        return Lookup(traj.pose[k], float(dt), False)
    at_ts = odo.pose[nearest_index(odo.t, ts)]
    at_slam = odo.pose[nearest_index(odo.t, traj.t[k])]
    return Lookup(compose(traj.pose[k], between(at_slam, at_ts)), float(dt), True)


def pose_interpolated(traj: Trajectory, ts: float) -> Lookup:
    """The lookup of Cartographer's tool (compute_relations_metrics_main.cc LookupTransform):
    linear interpolation between the trajectory poses around ts
    (transform::TransformInterpolationBuffer::Lookup), and outside the trajectory's span its
    first or last pose ("else if (time < earliest_time) return ...Lookup(earliest_time)")."""
    t = traj.t
    if ts <= t[0] or ts >= t[-1]:
        k = 0 if ts <= t[0] else len(t) - 1
        return Lookup(traj.pose[k], float(abs(ts - t[k])), False)
    j = int(np.searchsorted(t, ts, side="left"))
    if t[j] == ts:
        return Lookup(traj.pose[j], 0.0, False)
    i = j - 1
    f = (ts - t[i]) / (t[j] - t[i])
    a, b = traj.pose[i], traj.pose[j]
    pose = np.array([a[0] + f * (b[0] - a[0]), a[1] + f * (b[1] - a[1]), wrap(a[2] + f * wrap(b[2] - a[2]))])
    return Lookup(pose, float(min(ts - t[i], t[j] - ts)), False)


def relation_error(delta: np.ndarray, truth: np.ndarray, convention: str) -> tuple[float, float]:
    """(translational m, rotational rad) error of δ against δ*."""
    if convention == "kummerle":
        e = between(truth, delta)  # δ*⁻¹ ⊕ δ
    elif convention == "cartographer":
        e = compose(delta, inverse(truth))  # δ ⊕ δ*⁻¹
    else:
        raise ValueError(f"unknown convention {convention!r}")
    return float(math.hypot(e[0], e[1])), float(abs(wrap(e[2])))


def stats(v: np.ndarray) -> dict:
    """metricEvaluator's Statistics: mean, the n − 1 standard deviation, min, max, count."""
    n = len(v)
    if n == 0:
        return {"n": 0}
    return {
        "n": n,
        "mean": float(np.mean(v)),
        "std": float(np.std(v, ddof=1)) if n > 1 else 0.0,
        "min": float(np.min(v)),
        "max": float(np.max(v)),
    }


def score(relations: list[Relation], traj: Trajectory, odo: Trajectory | None, convention: str = "kummerle", lookup: str = "nearest"):
    """Per relation (t1, t2, translational m, rotational rad), and the summary."""
    if lookup not in ("nearest", "interpolate"):
        raise ValueError(f"unknown lookup {lookup!r}")
    if lookup == "interpolate" and np.any(np.diff(traj.t) <= 0):
        raise ValueError("interpolation needs strictly increasing trajectory times")
    cache: dict[float, Lookup] = {}

    def at(ts: float):
        if ts not in cache:
            cache[ts] = pose_nearest(traj, odo, ts) if lookup == "nearest" else pose_interpolated(traj, ts)
        return cache[ts]

    rows = []
    for r in relations:
        a, b = at(r.t1), at(r.t2)
        et, er = relation_error(between(a.pose, b.pose), r.delta, convention)
        rows.append((r.t1, r.t2, et, er))
    looked = list(cache.values())
    span = (float(traj.t.min()), float(traj.t.max()))
    et = np.array([x[2] for x in rows])
    er_deg = np.degrees(np.array([x[3] for x in rows]))
    summary = {
        "convention": convention,
        "lookup": lookup,
        "relations": len(relations),
        "scored": len(rows),
        "endpoints": {
            "distinct_times": len(cache),
            "outside_trajectory_span": sum(1 for ts in cache if ts < span[0] or ts > span[1]),
            "exact": sum(1 for v in looked if v.dt == 0.0),
            "within_0.1s": sum(1 for v in looked if 0.0 < v.dt <= MAX_DT_S),
            "corrected_by_odometry": sum(1 for v in looked if v.corrected),
            "max_dt_s": max((v.dt for v in looked), default=None),
        },
        "translational_m": stats(et),
        "translational_sq_m2": stats(et**2),
        "rotational_deg": stats(er_deg),
        "rotational_sq_deg2": stats(er_deg**2),
    }
    # Reported beside the pre-registered numbers, deciding nothing: the same errors split by the
    # time between a relation's two poses, under SPLIT_S (local tracking) or not (where loop
    # closure and global consistency decide).
    gap = np.array([abs(x[1] - x[0]) for x in rows])
    summary["by_time_gap"] = {
        "split_s": SPLIT_S,
        "short": {"translational_m": stats(et[gap < SPLIT_S]), "rotational_deg": stats(er_deg[gap < SPLIT_S])},
        "long": {"translational_m": stats(et[gap >= SPLIT_S]), "rotational_deg": stats(er_deg[gap >= SPLIT_S])},
    }
    return rows, summary


def main(argv=None) -> int:
    p = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    p.add_argument("--relations", required=True)
    p.add_argument("--trajectory", required=True, help="TUM file, or 'odometry': the log's own odometry at every laser message (the reference row)")
    p.add_argument("--log-export", help="vigil_slam_log export of the raw log (the odometry for the correction)")
    p.add_argument("--convention", choices=["kummerle", "cartographer"], default="kummerle")
    p.add_argument("--lookup", choices=["nearest", "interpolate"], default="nearest")
    p.add_argument("--out", help="summary JSON")
    p.add_argument("--errors", help="per-relation errors, TSV")
    a = p.parse_args(argv)
    rel = read_relations(a.relations)
    if a.trajectory == "odometry":
        if not a.log_export:
            p.error("--trajectory odometry needs --log-export")
        traj, traj_source = read_export_odometry(a.log_export, laser_only=True)
        traj_in = {"path": "odometry", "source": traj_source, "poses": len(traj.t)}
    else:
        traj = read_tum(a.trajectory)
        traj_in = {"path": a.trajectory, "sha256": sha256(a.trajectory), "poses": len(traj.t)}
    odo, odo_source = (read_export_odometry(a.log_export) if a.log_export else (None, None))
    rows, summary = score(rel, traj, odo, a.convention, a.lookup)
    summary["inputs"] = {
        "relations": {"path": a.relations, "sha256": sha256(a.relations)},
        "trajectory": traj_in,
        "log_export": {"path": a.log_export, "sha256": sha256(a.log_export), "odometry": odo_source} if a.log_export else None,
    }
    text = json.dumps(summary, indent=1)
    print(text)
    if a.out:
        with open(a.out, "w") as f:
            f.write(text + "\n")
    if a.errors:
        with open(a.errors, "w") as f:
            f.write("t1\tt2\ttrans_m\trot_rad\n")
            for t1, t2, et, er in rows:
                f.write(f"{t1:.6f}\t{t2:.6f}\t{et:.9f}\t{er:.9f}\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())
