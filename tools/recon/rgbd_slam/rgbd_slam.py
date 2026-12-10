"""Established RGB-D SLAM on the evaluation's datasets: inputs, runs, ATE/RPE, aligned poses.

The pre-registration (docs/results/recon_eval_preregistration.md, section 4 G2) fixes what is
run and scored: RTAB-Map's rtabmap-rgbd_dataset and ORB-SLAM3's rgbd_tum on ICL-NUIM living
room kt0-kt3, the 8 Replica renders and the 4 TUM Pioneer sequences; ATE RMSE and RPE (Sturm et
al., IROS 2012) with evo; RTAB-Map's own RMSE as the cross-check; a sequence on which a system
gives no pose for more than 10 % of the frames is excluded, not scored.

    python -I tools/recon/rgbd_slam/rgbd_slam.py conventions
    python -I tools/recon/rgbd_slam/rgbd_slam.py check-conventions DATASET SEQUENCE
    python -I tools/recon/rgbd_slam/rgbd_slam.py build-orbslam3
    python -I tools/recon/rgbd_slam/rgbd_slam.py io-check SYSTEM DATASET SEQUENCE [--prefix 150]
    python -I tools/recon/rgbd_slam/rgbd_slam.py run SYSTEM DATASET SEQUENCE --prereg-commit SHA
    python -I tools/recon/rgbd_slam/rgbd_slam.py score SYSTEM DATASET SEQUENCE --prereg-commit SHA
    python -I tools/recon/rgbd_slam/rgbd_slam.py summary [--json]

DATASET and SEQUENCE may be "all" (one after another: ICL-NUIM, Replica, TUM); a failure is
reported and the batch goes on. io-check --reuse re-reads the last prefix run.

SYSTEM is rtabmap or orbslam3; DATASET icl, tum or replica-renders. --target is the directory
holding data/, work/, runs/, src/ and logs/ (default code/target-recon of this checkout).

io-check runs a system on a short prefix with no ground truth in its view, then prints how far
the camera moved and turned in the estimate and in the ground truth over that prefix: an
input/output check (units, intrinsics, frame order), not a score. run and score compare with
the ground truth and refuse to unless --prereg-commit names a commit that holds the
pre-registration.

Per sequence, run writes runs/rgbdslam/<system>/<dataset>/<sequence>/:
    estimated.tum   the system's trajectory as it wrote it (system stamps, see view.json)
    aligned.tum     the estimate aligned to the ground truth in the dataset's frame, one pose per
                    ground-truth key it covers (ICL-NUIM: gt.freiburg timestamp; Replica: frame
                    number; TUM: the colour image's timestamp, within 0.02 s of a ground-truth one)
    metrics.json    ATE, RPE, coverage, runtime, image digest, commands, configuration, inputs
    raw/            the system's own output files and its log
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import platform
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
sys.path.append(str(HERE.parent))

import numpy as np  # noqa: E402

from host import cpu_model  # noqa: E402
import consistency  # noqa: E402
import conventions  # noqa: E402
import datasets  # noqa: E402
import scoring  # noqa: E402
import systems  # noqa: E402
import views  # noqa: E402

ROOT = HERE.parents[2]
DEFAULT_TARGET = ROOT / "code" / "target-recon"
PREREG = "docs/results/recon_eval_preregistration.md"
SYSTEMS = ("rtabmap", "orbslam3")


class Paths:
    def __init__(self, target: Path):
        self.target = target.resolve()
        self.data = self.target / "data"
        self.work = self.target / "work" / "rgbdslam"
        self.runs = self.target / "runs" / "rgbdslam"
        self.src = self.target / "src" / "rgbdslam"
        self.logs = self.target / "logs"


def sha256(path: Path) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        while chunk := f.read(1 << 20):
            h.update(chunk)
    return h.hexdigest()


def prereg_blob(commit: str) -> str:
    out = subprocess.run(["git", "-C", str(ROOT), "rev-parse", f"{commit}:{PREREG}"], capture_output=True, text=True)
    if out.returncode != 0:
        raise SystemExit(f"--prereg-commit {commit}: no {PREREG} in that commit; nothing is compared with the ground truth")
    return out.stdout.strip()


def versions() -> dict:
    import evo
    return {"python": platform.python_version(), "evo": evo.__version__, "numpy": np.__version__}


# --------------------------------------------------------------------------------------------


def cmd_conventions(_a, _p: Paths) -> int:
    out = {"sources": {k: {"url": u, "quotes": list(q)} for k, (u, q) in conventions.SOURCES.items()},
           "datasets": {k: {**v.__dict__, "intrinsics": v.intrinsics.__dict__} for k, v in conventions.DATASETS.items()},
           "checks": conventions.CHECKS}
    print(json.dumps(out, indent=1, default=str))
    return 0


def cmd_check_conventions(a, p: Paths) -> int:
    ds = conventions.spec(a.dataset)
    seq = datasets.locate(p.data, a.dataset, a.sequence)
    fr = datasets.frames(seq)
    raw = datasets.read_gt_raw(seq)
    index_keyed = ds.gt_key == "index"
    by_index = {f.index: f for f in fr}
    pairs = [(by_index[i], by_index[j]) for i, j in consistency.pick_pairs(len(fr), a.pairs, a.gap)]

    def key_of(f, offset):
        if index_keyed:
            return float(f.index + offset)
        # TUM: the ground-truth pose nearest the colour stamp, within 0.02 s.
        ks = gt_keys
        j = int(np.searchsorted(ks, f.stamp))
        c = min((x for x in (j - 1, j) if 0 <= x < len(ks)), key=lambda x: abs(ks[x] - f.stamp))
        return float(ks[c]) if abs(ks[c] - f.stamp) < conventions.MAX_DIFFERENCE_S else None

    gt_keys = np.array(sorted(raw))
    rows = consistency.score(pairs, lambda f: consistency.load_depth_m(f.depth, ds.depth_per_metre), raw, key_of,
                             ds.intrinsics, consistency.hypotheses(index_keyed))
    expect = consistency.Hypothesis(*conventions.expected_check(ds)).label()
    out = {"dataset": a.dataset, "sequence": a.sequence, "frames": len(fr), "pairs": len(pairs), "gap_frames": a.gap,
           "intrinsics": ds.intrinsics.__dict__, "depth_per_metre": ds.depth_per_metre,
           "gt_file": str(seq.gt_path), "gt_sha256": sha256(seq.gt_path), "expected": expect, "rows": rows}
    dst = p.work / "conventions" / f"{a.dataset}_{a.sequence}.json"
    dst.parent.mkdir(parents=True, exist_ok=True)
    dst.write_text(json.dumps(out, indent=1) + "\n")
    for r in rows:
        print(f"{r['hypothesis']:24s} pairs {r['pairs']:3d}  median |dz| {r['median_residual_m']:.4f} m  "
              f"within 2 cm {r['share_within_2cm']:.3f}  landing {r['share_landing']:.3f}")
    print(f"written: {dst}")
    if rows[0]["hypothesis"] != expect:
        print(f"MISMATCH: the data favour {rows[0]['hypothesis']}, conventions.py says {expect}")
        return 1
    print(f"OK: the data favour the conventions.py setting ({expect})")
    return 0


def cmd_build_orbslam3(_a, p: Paths) -> int:
    p.logs.mkdir(parents=True, exist_ok=True)
    rec = systems.build_orbslam3(p.src, p.logs / "rgbdslam-orbslam3-build.log")
    dst = p.work / "orbslam3_image.json"
    dst.parent.mkdir(parents=True, exist_ok=True)
    dst.write_text(json.dumps(rec, indent=1) + "\n")
    print(json.dumps(rec["image"], indent=1))
    return 0


def run_system(system: str, dataset: str, seq: datasets.Sequence, view: Path, raw: Path, p: Paths, tag: str) -> dict:
    if raw.exists():
        # A previous run's files are moved aside, never read as this run's.
        n = 1
        while raw.with_name(f"{raw.name}.prev{n}").exists():
            n += 1
        raw.rename(raw.with_name(f"{raw.name}.prev{n}"))
    raw.mkdir(parents=True)
    name = systems.container_name(system, dataset, seq.name, tag)
    if system == "rtabmap":
        cmd = systems.rtabmap_command(name, p.data, view, raw)
        image = systems.image_record(f"{systems.RTABMAP_REPO}@{systems.RTABMAP_DIGEST}")
    else:
        cmd = systems.orbslam3_command(name, p.data, view, raw, systems.orbslam3_settings(dataset, view))
        image = systems.image_record(systems.ORBSLAM3_IMAGE)
    load0 = os.getloadavg()
    status, secs = systems.run_logged(cmd, raw / "run.log")
    rec = {"command": cmd, "exit_status": status, "wall_seconds": secs, "image": image,
           "host": {"cpu": cpu_model(), "logical_cpus": os.cpu_count(), "load_average_1_5_15_start": load0,
                    "load_average_1_5_15_end": os.getloadavg()},
           "system_reported": systems.reported_times(system, (raw / "run.log").read_text(errors="replace"))}
    if system == "rtabmap" and (raw / "rtabmap.db").exists():
        pcmd = systems.rtabmap_params_command(name + "-params", raw)
        pstatus, _ = systems.run_logged(pcmd, raw / "params.ini")
        rec["params_command"] = pcmd
        rec["params_exit_status"] = pstatus
    if status != 0:
        print(f"{system} exited with {status}; log: {raw / 'run.log'}")
    return rec


IO_PREFIX = 150  # [D] frames of the I/O check (5 s at 30 Hz)
IO_STEP = 15  # [D] path length summed over every 15th pose (0.5 s at 30 Hz), so per-frame jitter does not count


def motion(keys_poses: list[tuple[float, np.ndarray]]) -> dict:
    """How far the camera went and turned over a list of poses: the path length over every
    IO_STEP-th pose, the largest distance from the first pose, and the angle between the first
    and the last orientation. Invariant to the world frame, so estimate and ground truth compare
    without any alignment."""
    pos = np.array([t[:3, 3] for _, t in keys_poses])
    sub = pos[::IO_STEP] if len(pos) else pos
    if len(pos) and (len(pos) - 1) % IO_STEP:
        sub = np.vstack([sub, pos[-1:]])
    path = float(np.sum(np.linalg.norm(np.diff(sub, axis=0), axis=1))) if len(sub) > 1 else 0.0
    reach = float(np.max(np.linalg.norm(pos - pos[0], axis=1))) if len(pos) else 0.0
    r = keys_poses[0][1][:3, :3].T @ keys_poses[-1][1][:3, :3]
    ang = float(np.degrees(np.arccos(np.clip((np.trace(r) - 1) / 2, -1, 1))))
    return {"path_length_m": path, "reach_m": reach, "net_rotation_deg": ang, "poses": len(pos), "step": IO_STEP}


def prefix_check(est: scoring.Estimate, fr: list, gt: dict, n: int) -> dict:
    """The I/O check: over the first n frames, how far the camera went and turned in the
    estimate and in the ground truth (no alignment, no error metric) [D: path within a factor 2,
    net turn within 10 deg or half the true turn]."""
    by_index = {f.index: f for f in fr[:n]}
    gkeys = np.array(sorted(gt))

    def gt_of(key):
        # The ground-truth pose nearest the key within TUM's 0.02 s (exact for frame numbers).
        j = int(np.searchsorted(gkeys, key))
        c = [x for x in (j - 1, j) if 0 <= x < len(gkeys)]
        best = min(c, key=lambda x: abs(gkeys[x] - key)) if c else None
        return gt[gkeys[best]] if best is not None and abs(gkeys[best] - key) <= conventions.MAX_DIFFERENCE_S else None

    common = [(i, gt_of(by_index[i].gt_key)) for i in est.frame_index if i in by_index]
    common = [(i, g) for i, g in common if g is not None]
    if len(common) < 2:
        return {"frames": n, "poses": len(common), "ok": False, "why": "fewer than 2 poses with ground truth in the prefix"}
    e_by = dict(zip(est.frame_index, est.poses))
    m_est = motion([(i, e_by[i]) for i, _ in common])
    m_gt = motion(common)
    ratio = m_est["path_length_m"] / m_gt["path_length_m"] if m_gt["path_length_m"] > 0 else None
    ok = (ratio is not None and 0.5 <= ratio <= 2.0
          and abs(m_est["net_rotation_deg"] - m_gt["net_rotation_deg"]) <= max(10.0, 0.5 * m_gt["net_rotation_deg"]))
    return {"frames": n, "estimate": m_est, "ground_truth": m_gt, "path_length_ratio": ratio, "ok": ok,
            "note": "I/O check on a prefix, no alignment and no error metric: order of magnitude only"}


def prefix_line(pc: dict) -> str:
    if "estimate" not in pc:
        return f"prefix {pc['frames']}: {pc['why']}"
    e, g = pc["estimate"], pc["ground_truth"]
    return (f"prefix {pc['frames']}: path {e['path_length_m']:.3f} m (estimate) vs {g['path_length_m']:.3f} m (ground truth), "
            f"reach {e['reach_m']:.3f} vs {g['reach_m']:.3f} m, net turn {e['net_rotation_deg']:.1f} vs "
            f"{g['net_rotation_deg']:.1f} deg: " + ("consistent order of magnitude" if pc["ok"] else "INCONSISTENT"))


def cmd_io_check(a, p: Paths) -> int:
    seq = datasets.locate(p.data, a.dataset, a.sequence)
    fr = datasets.truncate(datasets.frames(seq), a.prefix)
    gt = datasets.ground_truth(seq)
    view = views.build(seq, fr, gt, p.work / "views-io", with_gt=False, suffix=f"_prefix{a.prefix}",
                       converter=container_converter(p, a.system, a.dataset, a.sequence, f"io{a.prefix}"))
    out = p.work / "io-check" / a.system / a.dataset / a.sequence
    if a.reuse and (out / "io_check.json").exists():
        # Re-read the last prefix run's output instead of running the system again.
        rec = {k: v for k, v in json.loads((out / "io_check.json").read_text()).items()
               if k in ("command", "exit_status", "wall_seconds", "image", "host", "system_reported")}
    else:
        rec = run_system(a.system, a.dataset, seq, view, out / "raw", p, f"io{a.prefix}")
    traj = scoring.read_estimate(systems.collect(a.system, out / "raw"))
    est = scoring.to_frames(traj, fr)
    cov = scoring.coverage(est, fr)
    pc = prefix_check(est, fr, gt, len(fr))
    res = {"system": a.system, "dataset": a.dataset, "sequence": a.sequence, "prefix_frames": len(fr), "view": str(view),
           "coverage": cov, **pc, **rec}
    (out / "io_check.json").write_text(json.dumps(res, indent=1, default=str) + "\n")
    print(f"{a.system} {a.dataset}/{a.sequence}: poses for {cov['frames_with_pose']}/{cov['frames_total']} frames, "
          f"{rec['wall_seconds']:.0f} s; {prefix_line(pc)}")
    return 0 if pc["ok"] else 1


def export_agreement(raw: Path, fr: list) -> dict:
    """rtabmap-rgbd_dataset's own trajectory against rtabmap-export's from the same database:
    how many frames each covers and the largest position difference on the frames both cover
    (both are the run's optimised graph in the same RGBD-SLAM frame, so no alignment)."""
    a, b = raw / "rtabmap_poses.txt", raw / "rtabmap_export_poses.txt"
    out = {"rgbd_dataset_poses": a.exists(), "export_poses": b.exists()}
    if not b.exists():
        return out
    eb = scoring.to_frames(scoring.read_estimate(b), fr)
    out["export_frames"] = len(eb.frame_index)
    if a.exists():
        ea = scoring.to_frames(scoring.read_estimate(a), fr)
        pb = dict(zip(eb.frame_index, eb.poses))
        both = [(pa, pb[i]) for i, pa in zip(ea.frame_index, ea.poses) if i in pb]
        out["rgbd_dataset_frames"] = len(ea.frame_index)
        out["common_frames"] = len(both)
        out["max_position_difference_m"] = max((float(np.linalg.norm(x[:3, 3] - y[:3, 3])) for x, y in both), default=None)
    return out


def score_run(a, p: Paths, run_rec: dict | None) -> int:
    blob = prereg_blob(a.prereg_commit)
    ds = conventions.spec(a.dataset)
    seq = datasets.locate(p.data, a.dataset, a.sequence)
    fr = datasets.frames(seq)
    gt = datasets.ground_truth(seq)
    out = p.runs / a.system / a.dataset / a.sequence
    raw = out / "raw"
    if run_rec is None:
        run_rec = json.loads((raw / "run.json").read_text())
    export_rec = None
    if a.system == "rtabmap" and (raw / "rtabmap.db").exists():
        if not (raw / "rtabmap_export_poses.txt").exists():
            ecmd = systems.rtabmap_export_command(systems.container_name("rtabmap", a.dataset, a.sequence, "export"), raw)
            estatus, esecs = systems.run_logged(ecmd, raw / "export.log")
            export_rec = {"command": ecmd, "exit_status": estatus, "seconds": esecs}
            (raw / "export.json").write_text(json.dumps(export_rec, indent=1) + "\n")
        else:
            export_rec = json.loads((raw / "export.json").read_text()) if (raw / "export.json").exists() else {}
    try:
        src = systems.collect(a.system, raw)
    except SystemExit as e:
        src = None
        print(f"{a.system} {a.dataset}/{a.sequence}: {e}")
    if src is not None and src.stat().st_size > 0 and any(
            ln.strip() and not ln.startswith("#") for ln in src.read_text().splitlines()):
        systems.copy_raw(src, out / "estimated.tum")
        est = scoring.to_frames(scoring.read_estimate(out / "estimated.tum"), fr)
    else:
        # No trajectory, or an empty one: no frame has a pose (G2: excluded).
        est = scoring.Estimate([], np.array([]), [], 0)
        if (out / "estimated.tum").exists():
            (out / "estimated.tum").rename(out / "estimated.tum.stale")
    cov = scoring.coverage(est, fr)
    cov["trajectory_file"] = str(src) if src is not None else None
    if export_rec is not None:
        export_rec = {**export_rec, **export_agreement(raw, fr),
                      "role": "diagnostic only, never scored (systems.rtabmap_export_command)"}
        if src is None:
            export_rec["rgbd_dataset_export_error"] = [
                ln.strip() for ln in (raw / "run.log").read_text(errors="replace").splitlines()
                if "exportPoses" in ln or ("Saving " in ln and "failed" in ln)]
    view = Path(run_rec["view"])
    m = {
        "system": a.system,
        "dataset": a.dataset,
        "sequence": a.sequence,
        "preregistration": {"commit": a.prereg_commit, "file": PREREG, "blob": blob},
        "coverage": cov,
        "scored": not cov["excluded"],
        "runtime_s": run_rec["wall_seconds"],
        "run": run_rec,
        "inputs": {**datasets.fetch_record(p.data, seq), "sequence_root": str(seq.root), "gt_path": str(seq.gt_path),
                   "gt_sha256": sha256(seq.gt_path), "view": str(view),
                   "view_json_sha256": sha256(view / "view.json")},
        "config": {
            "dataset": {**ds.__dict__, "intrinsics": ds.intrinsics.__dict__},
            "system": ({"image": f"{systems.RTABMAP_REPO}:{systems.RTABMAP_TAG}@{systems.RTABMAP_DIGEST}",
                        "version": systems.RTABMAP_VERSION, "non_default_parameters": dict(systems.RTABMAP_PARAMS),
                        "calibration": "the tool's own (freiburg2)" if a.dataset == "tum" else str(view / "rtabmap_calib.yaml")}
                       if a.system == "rtabmap" else
                       {"image": systems.ORBSLAM3_IMAGE, "commit": conventions.ORBSLAM3_COMMIT,
                        "settings": systems.orbslam3_settings(a.dataset, view)}),
            "limits": {"cpus": systems.CPUS, "nice": 19, "env": dict(systems.LIMITS_ENV)},
            "estimate_stamps": "system stamps; each names one frame of view.json (within 1 ms)",
            "aligned_keys": {"tum": "colour image timestamp (s)", "icl": "gt.freiburg timestamp",
                             "replica-renders": "frame number (line of traj.txt, from 0)"}[a.dataset],
        },
        "tools": versions(),
        "io_prefix_check": prefix_check(est, fr, gt, IO_PREFIX),
    }
    if export_rec is not None:
        m["rtabmap_export"] = export_rec
    print(f"{a.system} {a.dataset}/{a.sequence}: {prefix_line(m['io_prefix_check'])}")
    if not cov["excluded"]:
        metrics, aligned = scoring.score(est, gt, ds.rpe_delta)
        m.update(metrics)
        m["rpe"]["delta_units"] = "s" if ds.gt_key == "stamp" else "frames"
        m["rpe"]["delta_source"] = ds.rpe_delta_source
        if seq.alt_gt_path is not None:
            # ICL-NUIM: the same score against the separately downloaded gt.freiburg the
            # pre-registration lists (the primary is the archive's own file, RECON-EVAL's choice).
            alt, _ = scoring.score(est, datasets.ground_truth(seq, seq.alt_gt_path), ds.rpe_delta)
            m["alt_ground_truth"] = {"file": str(seq.alt_gt_path), "sha256": sha256(seq.alt_gt_path),
                                     "why": "the file the pre-registration lists; the primary score uses the archive's own",
                                     "associated_poses": alt["associated_poses"], "ate_m": alt["ate_m"], "rpe": alt["rpe"]}
        # Back in the ground-truth file's own convention (conventions.from_optical: ICL-NUIM's mirror).
        scoring.write_aligned(out / "aligned.tum", [(k, conventions.from_optical(ds, t)) for k, t in aligned],
                              m["config"]["aligned_keys"] + ("; poses in gt.freiburg's own left-handed POV-Ray convention "
                                                             "(use with fy = -480, as the file's own poses)"
                                                             if ds.gt_handedness == "left" else ""))
        if a.system == "rtabmap":
            f = raw / "rtabmap_rmse.txt"
            if f.exists():
                own = scoring.read_rtabmap_rmse(f)
                m["rtabmap_own_rmse"] = {"file": str(f), **own,
                                         "ate_rmse_difference_m": m["ate_m"]["rmse"] - own.get("translational_rmse", float("nan"))}
            else:
                m["rtabmap_own_rmse"] = None
    else:
        if (out / "aligned.tum").exists():
            (out / "aligned.tum").rename(out / "aligned.tum.excluded-stale")
        if a.system == "rtabmap" and (raw / "rtabmap_rmse.txt").exists():
            # Not a score (the sequence is excluded): what RTAB-Map's own tool logged, on its own graph.
            m["rtabmap_own_rmse_unscored"] = {"file": str(raw / "rtabmap_rmse.txt"), **scoring.read_rtabmap_rmse(raw / "rtabmap_rmse.txt")}
    (out / "metrics.json").write_text(json.dumps(m, indent=1, default=str) + "\n")
    msg = (f"ATE RMSE {m['ate_m']['rmse'] * 100:.2f} cm, RPE {m['rpe']['translation_m']['rmse'] * 100:.2f} cm / "
           f"{m['rpe']['rotation_deg']['rmse']:.2f} deg per {ds.rpe_delta:g} {m['rpe']['delta_units']}") if m["scored"] else "EXCLUDED"
    print(f"{a.system} {a.dataset}/{a.sequence}: poses {cov['frames_with_pose']}/{cov['frames_total']}, {msg}")
    return 0


def cmd_run(a, p: Paths) -> int:
    prereg_blob(a.prereg_commit)
    seq = datasets.locate(p.data, a.dataset, a.sequence)
    fr = datasets.frames(seq)
    gt = datasets.ground_truth(seq)
    out = p.runs / a.system / a.dataset / a.sequence
    if (out / "metrics.json").exists() and not a.again:
        raise SystemExit(f"{out} holds a finished run; --again to run it again")
    view = views.build(seq, fr, gt, p.work / "views", with_gt=True,
                       converter=container_converter(p, a.system, a.dataset, a.sequence, ""))
    rec = run_system(a.system, a.dataset, seq, view, out / "raw", p, "")
    rec["view"] = str(view)
    (out / "raw" / "run.json").write_text(json.dumps(rec, indent=1, default=str) + "\n")
    # A run that ends without a trajectory is scored as one with no pose (excluded), and reported.
    return score_run(a, p, rec)


def cmd_score(a, p: Paths) -> int:
    return score_run(a, p, None)


def cmd_convert_depth(a, _p: Paths) -> int:
    """Run a job list views.build wrote (systems.convert_in_container runs this in a container)."""
    jobs = json.loads(Path(a.jobfile).read_text())
    n = views.convert_jobs(jobs, a.workers)
    print(f"converted {n} of {len(jobs)} depth images")
    return 0


def container_converter(p: Paths, system: str, dataset: str, sequence: str, tag: str):
    def run(jobs: list[list]) -> None:
        view = Path(jobs[0][1]).parent.parent
        name = systems.container_name("convert", dataset, sequence, f"{system}-{tag}" if tag else system)
        rec = systems.convert_in_container(jobs, name, p.data, view)
        print(f"converted {rec['frames']} depth images in {rec['seconds']:.0f} s ({name})", flush=True)
    return run


def summary_rows(runs: Path) -> list[dict]:
    """One row per finished run (runs/rgbdslam/<system>/<dataset>/<sequence>/metrics.json)."""
    rows = []
    for system in SYSTEMS:
        for d, s in batch_items("all", "all"):
            f = runs / system / d / s / "metrics.json"
            if not f.exists():
                rows.append({"system": system, "dataset": d, "sequence": s, "status": "not run"})
                continue
            m = json.loads(f.read_text())
            c = m["coverage"]
            row = {"system": system, "dataset": d, "sequence": s,
                   "status": "scored" if m["scored"] else "excluded",
                   "poses": f"{c['frames_with_pose']}/{c['frames_total']}", "missing_share": c["missing_share"],
                   "runtime_s": m["runtime_s"], "aligned": str(f.parent / "aligned.tum") if m["scored"] else None,
                   "io_prefix_ok": m.get("io_prefix_check", {}).get("ok")}
            if m["scored"]:
                row.update({"ate_rmse_m": m["ate_m"]["rmse"], "ate_mean_m": m["ate_m"]["mean"], "ate_max_m": m["ate_m"]["max"],
                            "rpe_trans_rmse_m": m["rpe"]["translation_m"]["rmse"], "rpe_rot_rmse_deg": m["rpe"]["rotation_deg"]["rmse"],
                            "rpe_delta": f"{m['rpe']['delta']:g} {m['rpe']['delta_units']}",
                            "associated": m["associated_poses"]})
                own = m.get("rtabmap_own_rmse")
                if own:
                    row["rtabmap_own_rmse_m"] = own.get("translational_rmse")
                if "alt_ground_truth" in m:
                    row["ate_rmse_prereg_gt_file_m"] = m["alt_ground_truth"]["ate_m"]["rmse"]
            rows.append(row)
    return rows


def cmd_summary(a, p: Paths) -> int:
    rows = summary_rows(p.runs)
    if a.json:
        print(json.dumps(rows, indent=1))
        return 0
    for line in summary_table(rows):
        print(line)
    return 0


def summary_table(rows: list[dict]) -> list[str]:
    def cm(v):
        return f"{v * 100:.2f}" if isinstance(v, float) else ""

    head = ["system", "dataset", "sequence", "status", "poses", "ATE RMSE cm", "ATE mean cm", "ATE max cm",
            "RPE trans RMSE cm", "RPE rot RMSE deg", "RPE delta", "RTAB-Map own RMSE cm", "runtime s"]
    out = ["| " + " | ".join(head) + " |", "|" + "---|" * len(head)]
    for r in rows:
        rot = r.get("rpe_rot_rmse_deg")
        cells = [r["system"], r["dataset"], r["sequence"], r["status"], r.get("poses", ""), cm(r.get("ate_rmse_m")),
                 cm(r.get("ate_mean_m")), cm(r.get("ate_max_m")), cm(r.get("rpe_trans_rmse_m")),
                 f"{rot:.2f}" if isinstance(rot, float) else "", r.get("rpe_delta", ""), cm(r.get("rtabmap_own_rmse_m")),
                 f"{r['runtime_s']:.0f}" if "runtime_s" in r else ""]
        out.append("| " + " | ".join(cells) + " |")
    return out


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--target", type=Path, default=DEFAULT_TARGET)
    sub = ap.add_subparsers(dest="command", required=True)
    sub.add_parser("conventions")
    c = sub.add_parser("check-conventions")
    c.add_argument("dataset")
    c.add_argument("sequence")
    c.add_argument("--pairs", type=int, default=24)
    c.add_argument("--gap", type=int, default=15)
    sub.add_parser("build-orbslam3")
    io = sub.add_parser("io-check")
    io.add_argument("system", choices=SYSTEMS)
    io.add_argument("dataset")
    io.add_argument("sequence")
    io.add_argument("--prefix", type=int, default=IO_PREFIX)
    io.add_argument("--reuse", action="store_true", help="re-check the last prefix run's output, without running again")
    for name in ("run", "score"):
        r = sub.add_parser(name)
        r.add_argument("system", choices=SYSTEMS)
        r.add_argument("dataset")
        r.add_argument("sequence")
        r.add_argument("--prereg-commit", required=True)
        if name == "run":
            r.add_argument("--again", action="store_true")
    s = sub.add_parser("summary")
    s.add_argument("--json", action="store_true")
    cd = sub.add_parser("convert-depth")
    cd.add_argument("jobfile")
    cd.add_argument("--workers", type=int, default=2)
    a = ap.parse_args(argv)
    p = Paths(a.target)
    fn = {"conventions": cmd_conventions, "check-conventions": cmd_check_conventions,
          "build-orbslam3": cmd_build_orbslam3, "io-check": cmd_io_check, "run": cmd_run,
          "score": cmd_score, "summary": cmd_summary, "convert-depth": cmd_convert_depth}[a.command]
    if getattr(a, "dataset", None) == "all" or getattr(a, "sequence", None) == "all":
        return batch(a, p, fn)
    return fn(a, p)


def batch_items(dataset: str, sequence: str) -> list[tuple[str, str]]:
    """DATASET SEQUENCE with "all" for either: G2's datasets first (ICL-NUIM, Replica), then TUM."""
    names = ("icl", "replica-renders", "tum") if dataset == "all" else (dataset,)
    out = []
    for d in names:
        ds = conventions.spec(d)
        out += [(d, s) for s in (ds.sequences if sequence == "all" else (sequence,))]
    return out


def batch(a, p: Paths, fn) -> int:
    """One sequence after another; a failure is reported and the batch goes on."""
    status = 0
    for d, s in batch_items(a.dataset, a.sequence):
        a.dataset, a.sequence = d, s
        print(f"== {a.command} {getattr(a, 'system', '')} {d}/{s}", flush=True)
        try:
            rc = fn(a, p)
        except (SystemExit, Exception) as e:  # noqa: BLE001 - reported, and the batch goes on
            print(f"FAILED {d}/{s}: {type(e).__name__}: {e}", flush=True)
            rc = 1
        status |= bool(rc)
        sys.stdout.flush()
    return status


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
