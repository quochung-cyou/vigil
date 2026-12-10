"""Runs and verdicts of the geometry gates of
docs/results/recon_eval_preregistration.md (G1, G2), one sequence at a time.

    python -I tools/recon/run.py g1 DATASET SEQUENCE --data DATA --runs RUNS --bin VIGIL_RECON_EVAL
    python -I tools/recon/run.py g2 DATASET SEQUENCE --data DATA --runs RUNS --bin VIGIL_RECON_EVAL --aligned ALIGNED.tum --system NAME
    python -I tools/recon/run.py verdicts --runs RUNS --out TABLE.json

g1: RUNS/recon/DATASET/SEQUENCE/manifest.json (manifest.py, once), then for the
keyframe and every-frame variants under …/gt/<variant>/: the product
(vigil_recon_eval), Open3D on the frames it used (geometry.py fuse), and the
scores of both meshes (geometry.py score; the product's published 6 cm mesh
too, ungated).

g2: the same at the keyframes, with the poses of an RGB-D SLAM system
(ALIGNED.tum: TUM format, aligned to the ground truth in the dataset's frame,
one pose per frame index or timestamp of the sequence), under
…/<system>/keyframes/. The frames are the ground-truth run's keyframes, so
both pose sets fuse the same images.

verdicts: every metrics.json under RUNS/recon against the pre-registered rules.
Each step skips work whose output exists; nothing is overwritten. Each step it
runs leaves a record beside its output, <dir>/steps/<step>.json (host.py: the
command, the commit, the CPU and its load at start and end, the wall time).
"""

from __future__ import annotations

import argparse
import json
import math
import subprocess
import sys
from pathlib import Path

import numpy as np

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
PY = [sys.executable, "-I"]

import host  # noqa: E402

# Pre-registered G1 and G2 rules.
G1_F_MARGIN = 0.02
G1_CM_MARGIN = 0.5
G2_DROP_MARGIN = 0.03
G2_MAX_MISSING = 0.10

# Ungated Open3D readings at other mesh weight thresholds (geometry.py
# --weight-threshold), beside the gated threshold 3. Open3D's
# ExtractTriangleMesh skips a cube whose weight is <= the threshold
# (VoxelBlockGridImpl.h, v0.20.0), so threshold t keeps surfaces fused from
# more than t frames. Each entry: (threshold, the variants it runs on).
# - "1", added after the first G1 run (2026-11-14): what the pre-registered
#   threshold 3 costs Open3D in completion. At the keyframes only, where few
#   frames see each surface (the host's load left no time for it on every frame).
# - "2.5", added after the threshold-semantics finding (2026-11-15): Open3D
#   keeping surfaces fused from at least 3 frames, the reading of the product's
#   MESH_MIN_WEIGHT = 3. Both variants.
UNGATED_O3D_THRESHOLDS = (("1", ("keyframes",)), ("2.5", ("keyframes", "all")))


def gt_paths(data: Path, dataset: str, seq: str) -> tuple[Path, Path | None]:
    sys.path.insert(0, str(HERE))
    import manifest

    gt = manifest.gt_geometry_path(data, dataset, seq)
    if gt is None:
        raise SystemExit(f"{dataset}/{seq}: no ground-truth geometry")
    culled = None
    if dataset == "replica-renders":
        root = data / "replica-renders" / "extracted" / "cull_replica_mesh"
        hits = sorted(root.rglob(f"{seq}*.ply")) if root.exists() else []
        culled = hits[0] if hits else None
    return gt, culled


def sh(cmd: list, out_dir: Path, step: str) -> None:
    """Run from this checkout's root, so the product's provenance names its
    commit; the step's record (host.py: command, commit, CPU, load, wall time)
    goes to OUT_DIR/steps/STEP.json."""
    print("+", " ".join(str(c) for c in cmd), flush=True)
    host.run_recorded(cmd, out_dir / "steps" / f"{step}.json", HERE.parents[1])


def one_variant(base: Path, frames: str, manifest_path: Path, bin_: Path, gt: Path, culled: Path | None) -> None:
    if not (base / "ours_run.json").exists():
        sh([bin_, "--manifest", manifest_path, "--out", base, "--frames", frames], base, "product")
    if not (base / "o3d_mesh.ply").exists():
        sh(PY + [HERE / "geometry.py", "fuse", "--frames", base / "frames_used.json", "--run", base / "ours_run.json", "--out", base / "o3d_mesh.ply"], base, "open3d-fuse")
    if not (base / "metrics.json").exists():
        cmd = PY + [HERE / "geometry.py", "score", "--frames", base / "frames_used.json", "--run", base / "ours_run.json", "--gt", gt]
        for r in ("ours_mesh_3cm.ply", "o3d_mesh.ply", "ours_mesh_6cm.ply"):
            cmd += ["--rec", base / r]
        if culled is not None:
            cmd += ["--gt-culled", culled]
        sh(cmd + ["--out", base / "metrics.json"], base, "score")
    for threshold, variants in UNGATED_O3D_THRESHOLDS:
        if frames not in variants:
            continue
        mesh, metrics = base / f"o3d_w{threshold}_mesh.ply", base / f"metrics_o3d_w{threshold}.json"
        if not mesh.exists():
            sh(PY + [HERE / "geometry.py", "fuse", "--frames", base / "frames_used.json", "--run", base / "ours_run.json", "--weight-threshold", threshold, "--out", mesh], base, f"open3d-w{threshold}-fuse")
        if not metrics.exists():
            sh(PY + [HERE / "geometry.py", "score", "--frames", base / "frames_used.json", "--run", base / "ours_run.json", "--gt", gt, "--rec", mesh, "--out", metrics], base, f"score-open3d-w{threshold}")


def ensure_manifest(dataset: str, seq: str, data: Path, runs: Path) -> Path:
    m = runs / "recon" / dataset / seq / "manifest.json"
    if not m.exists():
        sh(PY + [HERE / "manifest.py", dataset, seq, "--data", data, "--out", m], m.parent, "manifest")
    return m


def g1(a) -> None:
    m = ensure_manifest(a.dataset, a.sequence, a.data, a.runs)
    gt, culled = gt_paths(a.data, a.dataset, a.sequence)
    for frames in ("keyframes", "all") if a.frames == "both" else (a.frames,):
        one_variant(m.parent / "gt" / frames, frames, m, a.bin, gt, culled)


def read_tum(path: Path) -> dict[float, np.ndarray]:
    sys.path.insert(0, str(HERE))
    import manifest

    return {round(t, 6): T for t, T in manifest.read_tum_poses(path)}


def g2(a) -> None:
    """Estimated poses swapped into the ground-truth run's keyframes."""
    sys.path.insert(0, str(HERE))
    m_path = ensure_manifest(a.dataset, a.sequence, a.data, a.runs)
    gt_run = m_path.parent / "gt" / "keyframes"
    if not (gt_run / "frames_used.json").exists():
        raise SystemExit(f"run g1 first: {gt_run}")
    gt_frames = json.loads((gt_run / "frames_used.json").read_text())
    est = read_tum(a.aligned)
    T_eval = np.array(gt_frames["T_eval_from_dataset"]).reshape(4, 4)
    all_frames = json.loads(m_path.read_text())["frames"]
    covered = sum(1 for f in all_frames if round(key_of(a.dataset, f), 6) in est)
    missing = 1 - covered / len(all_frames)
    out = m_path.parent / a.system / "keyframes"
    status = {"system": a.system, "aligned": str(a.aligned), "framesWithPose": covered, "framesTotal": len(all_frames), "missingShare": missing}
    if missing > G2_MAX_MISSING:
        status["excluded"] = f"no pose for {missing:.1%} of the frames (> {G2_MAX_MISSING:.0%}, pre-registered)"
        out.mkdir(parents=True, exist_ok=True)
        (out / "excluded.json").write_text(json.dumps(status, indent=1) + "\n")
        print(status["excluded"])
        return
    A = freiburg_to_povray(a.data, a.sequence) if a.dataset == "icl" else None
    kept = []
    for f in gt_frames["frames"]:
        T = est.get(round(key_of(a.dataset, f), 6))
        if T is None:
            continue
        g = dict(f)
        g["T_eval_cam"] = [float(x) for x in (T_eval @ dataset_cam_convention(a.dataset, T, A)).reshape(-1)]
        kept.append(g)
    est_manifest = dict(gt_frames, frames=kept, source=dict(gt_frames.get("source", {}), poses=status))
    mp = out.parent / "manifest.json"
    if not mp.exists():
        out.parent.mkdir(parents=True, exist_ok=True)
        mp.write_text(json.dumps(est_manifest, indent=1) + "\n")
    gt, culled = gt_paths(a.data, a.dataset, a.sequence)
    one_variant(out, "all", mp, a.bin, gt, culled)


def key_of(dataset: str, f: dict) -> float:
    """The key an aligned trajectory uses for a frame: TUM timestamps, else frame indices."""
    return f["t"] if dataset == "tum" else float(f["index"])


def freiburg_to_povray(data: Path, seq: str) -> np.ndarray:
    """The rigid transform from ICL-NUIM's gt.freiburg world to POV-Ray's (the mesh's,
    and the manifests' dataset frame): Horn's least-squares fit of every camera centre,
    gt.freiburg stamp k against gt.sim block k - 1 (manifest.py icl_sim_frames). Both
    files hold the same cameras, so the fit's residual is reported and must be tiny."""
    sys.path.insert(0, str(HERE))
    import manifest

    k_ = int(seq.removeprefix("lr_kt"))
    frei = {int(round(t)): T for t, T in manifest.read_tum_poses(data / "icl" / "extracted" / f"living_room_traj{k_}n_frei_png" / f"livingRoom{k_}n.gt.freiburg")}
    rows = [[float(x) for x in l.split()] for l in (data / "icl" / f"livingRoom{k_}n.gt.sim").read_text().splitlines() if l.strip()]
    sim = [np.array(rows[b : b + 3]) for b in range(0, len(rows), 3)]
    ks = [k for k in sorted(frei) if 1 <= k <= len(sim)]
    P = np.array([frei[k][:3, 3] for k in ks])
    Q = np.array([sim[k - 1][:, 3] for k in ks])
    mp, mq = P.mean(0), Q.mean(0)
    U, _, Vt = np.linalg.svd((P - mp).T @ (Q - mq))
    D = np.diag([1, 1, np.sign(np.linalg.det(Vt.T @ U.T))])
    R = Vt.T @ D @ U.T
    A = np.eye(4)
    A[:3, :3], A[:3, 3] = R, mq - R @ mp
    resid = float(np.max(np.linalg.norm((P @ R.T + A[:3, 3]) - Q, axis=1)))
    if resid > 1e-4:
        raise SystemExit(f"icl {seq}: gt.freiburg and gt.sim do not hold the same cameras ({resid:.2e} m)")
    return A


def dataset_cam_convention(dataset: str, T: np.ndarray, A: np.ndarray | None = None) -> np.ndarray:
    """An estimated pose in the dataset's frame and camera axes, as the manifest's
    frames are before T_eval_from_dataset.

    ICL-NUIM: the RGB-D SLAM tool writes its aligned trajectory in gt.freiburg's own
    convention (POV-Ray's y-up camera, used with fy = -480; RECON-RGBDSLAM's
    conventions.py), so the manifest's form is A @ T @ FLIP_Y with A from
    freiburg_to_povray, as icl_sim_frames builds it from gt.sim."""
    if dataset == "icl":
        return A @ T @ np.diag([1.0, -1.0, 1.0, 1.0])
    return T


def rig(a) -> None:
    """The sensor-gap renders (pre-registration "Sensor gap", Amendment 2 A2.1):
    robot and person-height rigs along one path through the ground-truth mesh,
    the product on each, and the gap measurement of each. --rigs names the rigs
    (default both); Amendment 2 renders ARKitScenes with the robot rig only."""
    m = ensure_manifest(a.dataset, a.sequence, a.data, a.runs)
    if a.dataset == "arkitscenes":
        sys.path.insert(0, str(HERE))
        import manifest

        gt = manifest.arkit_root(a.data, a.sequence) / f"{a.sequence}_3dod_mesh.ply"
    else:
        gt, _ = gt_paths(a.data, a.dataset, a.sequence)
    import render_rig

    rigs = render_rig.rig_names(a.rigs)
    rig_json = a.runs / "rig" / "rig.json"
    if not rig_json.exists():
        rig_json.parent.mkdir(parents=True, exist_ok=True)
        out = subprocess.run([str(a.bin), "--rig"], check=True, capture_output=True, text=True, cwd=HERE.parents[1]).stdout
        rig_json.write_text(out)
    base = a.runs / "rig" / a.dataset / a.sequence
    if not (base / "path.json").exists():
        sh(PY + [HERE / "render_rig.py", "--mesh", gt, "--manifest", m, "--rig", rig_json, "--out", base, "--rigs", ",".join(rigs)], base, "render")
    for name in rigs:
        run_dir = base / name / "run"
        if not (run_dir / "ours_run.json").exists():
            # The rig's frames are the keyframes by construction (0.25 m of travel, 45° of turn of
            # the base); the camera-axis rule would drop the turns of the tilted camera (44°).
            sh([a.bin, "--manifest", base / name / "manifest.json", "--out", run_dir, "--frames", "all"], run_dir, "product")
        if not (run_dir / "gap.json").exists():
            sh(PY + [HERE / "geometry.py", "gap", "--frames", run_dir / "frames_used.json", "--path", base / "path.json", "--gt", gt, "--rec", run_dir / "ours_mesh_3cm.ply", "--out", run_dir / "gap.json"], run_dir, "gap")


ARKIT_MAX_POSE_CHECK_M = 0.02  # Amendment 1


def handheld(a) -> None:
    """The product on a sequence's own frames at its keyframes, for O1 and R1
    (no geometry score). An ARKitScenes scan whose pose check exceeds 2 cm
    median is left out (Amendment 1). A scan whose evaluation frame cannot be
    made (manifest.py finds no floor) is left out too, and named, with the
    reason manifest.py gave."""
    out = a.runs / "recon" / a.dataset / a.sequence / "gt" / "keyframes"
    try:
        m = ensure_manifest(a.dataset, a.sequence, a.data, a.runs)
    except subprocess.CalledProcessError:
        probe = subprocess.run(PY + [str(HERE / "manifest.py"), a.dataset, a.sequence, "--data", str(a.data), "--out", str(out.parent / "manifest-failed.json")],
                               capture_output=True, text=True, cwd=HERE.parents[1])
        reason = (probe.stderr.strip().splitlines() or ["unknown"])[-1]
        out.mkdir(parents=True, exist_ok=True)
        (out / "excluded.json").write_text(json.dumps({"rule": "no evaluation frame", "reason": reason}) + "\n")
        print(f"{a.sequence}: excluded, {reason}")
        return
    check = json.loads(m.read_text()).get("poseCheckMedianM")
    if a.dataset == "arkitscenes" and (check is None or check > ARKIT_MAX_POSE_CHECK_M):
        out.mkdir(parents=True, exist_ok=True)
        (out / "excluded.json").write_text(json.dumps({"poseCheckMedianM": check, "rule": "Amendment 1: over 2 cm median"}) + "\n")
        print(f"{a.sequence}: excluded, pose check {check}")
        return
    if not (out / "ours_run.json").exists():
        sh([a.bin, "--manifest", m, "--out", out, "--frames", "keyframes"], out, "product")


def verdicts(a) -> None:
    rows = verdict_rows(a.runs, lambda p: json.loads(p.read_text()))
    a.out.write_text(json.dumps(rows, indent=1) + "\n")
    for r in rows:
        o, b = r["ours"], r["open3d"]
        fmt = lambda x: f"acc {x['accuracyCm']:.2f} comp {x['completionCm']:.2f} F {x['fscore5cm']:.3f}" if x else "-"
        print(f"{r['dataset']}/{r['sequence']} {r['poses']}/{r['frames']}: ours {fmt(o)} | open3d {fmt(b)} | G1 {r.get('g1Pass')} {r.get('g2', '')}")


def verdict_rows(runs: Path, read_json) -> list[dict]:
    """G1 and G2 against the pre-registered rules, one row per RUNS/recon/<dataset>/<sequence>/<poses>/<frames>/metrics.json.
    `read_json(path)` reads each file (the results page passes one that records the file's sha256)."""
    rows = []
    for mpath in sorted(runs.glob("recon/*/*/*/*/metrics.json")):
        variant, poses, seq, dataset = mpath.parent.name, mpath.parent.parent.name, mpath.parent.parent.parent.name, mpath.parent.parent.parent.parent.name
        m = read_json(mpath)
        rec = {Path(k).name: v["observedGroundTruth"] for k, v in m["reconstructions"].items()}
        ours, o3d_ = rec.get("ours_mesh_3cm.ply"), rec.get("o3d_mesh.ply")
        row = {"dataset": dataset, "sequence": seq, "poses": poses, "frames": variant, "ours": ours, "open3d": o3d_, "ours6cm": rec.get("ours_mesh_6cm.ply"), "metrics": str(mpath)}
        if ours and o3d_ and o3d_.get("empty"):
            # The baseline made no surface at the pre-registered weight: nothing to compare against.
            row["g1Pass"] = "not evaluable (Open3D made no surface)"
        elif ours and o3d_:
            checks = {
                "F": ours["fscore5cm"] >= o3d_["fscore5cm"] - G1_F_MARGIN,
                "accuracy": ours["accuracyCm"] <= o3d_["accuracyCm"] + G1_CM_MARGIN,
                "completion": ours["completionCm"] <= o3d_["completionCm"] + G1_CM_MARGIN,
            }
            row["g1Checks"] = checks
            row["g1Pass"] = all(checks.values())
        rows.append(row)
    # G2: drop from the ground-truth keyframe run, ours against Open3D's.
    by = {(r["dataset"], r["sequence"], r["poses"], r["frames"]): r for r in rows}
    for r in rows:
        if r["poses"] == "gt" or r["frames"] != "keyframes":
            continue
        ref = by.get((r["dataset"], r["sequence"], "gt", "keyframes"))
        if ref and r["ours"] and r["open3d"] and (r["open3d"].get("empty") or ref["open3d"].get("empty")):
            r["g2"] = {"pass": "not evaluable (Open3D made no surface)"}
        elif ref and r["ours"] and r["open3d"]:
            d_ours = ref["ours"]["fscore5cm"] - r["ours"]["fscore5cm"]
            d_o3d = ref["open3d"]["fscore5cm"] - r["open3d"]["fscore5cm"]
            r["g2"] = {"dropOurs": d_ours, "dropOpen3d": d_o3d, "pass": d_ours <= d_o3d + G2_DROP_MARGIN}
    return rows


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    for name in ("g1", "g2", "rig", "handheld"):
        p = sub.add_parser(name)
        p.add_argument("dataset")
        p.add_argument("sequence")
        p.add_argument("--data", type=Path, required=True)
        p.add_argument("--runs", type=Path, required=True)
        p.add_argument("--bin", type=Path, required=True)
        if name == "g1":
            p.add_argument("--frames", choices=["keyframes", "all", "both"], default="both")
        if name == "rig":
            p.add_argument("--rigs", default="robot,person", help="rigs to render and run (Amendment 2: ARKitScenes with the robot rig only)")
        if name == "g2":
            p.add_argument("--aligned", type=Path, required=True)
            p.add_argument("--system", required=True)
    v = sub.add_parser("verdicts")
    v.add_argument("--runs", type=Path, required=True)
    v.add_argument("--out", type=Path, required=True)
    a = ap.parse_args(argv)
    {"g1": g1, "g2": g2, "rig": rig, "handheld": handheld, "verdicts": verdicts}[a.cmd](a)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
