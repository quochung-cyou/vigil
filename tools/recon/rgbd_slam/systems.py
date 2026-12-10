"""The two SLAM systems, each run in its container on a view (views.py).

RTAB-Map (M. Labbe, F. Michaud, J. Field Robotics 36(2), 2019; BSD-3): the authors' image
introlab3it/rtabmap:jammy, its tool rtabmap-rgbd_dataset, pinned by digest. One parameter differs
from RTAB-Map's defaults [D]: Rtabmap/CreateIntermediateNodes true. By default the tool keeps a
node (and so a pose) only at Rtabmap/DetectionRate, 1 Hz (rtabmap-intermediate-nodes); with
intermediate nodes every frame odometry tracks becomes a node of the graph and gets an optimised
pose, which G2's per-frame coverage and fusion at the product's keyframes need.

ORB-SLAM3 (C. Campos et al., IEEE T-RO 37(6), 2021; GPLv3): v1.0-release built from source in
ubuntu:22.04 (docker/orbslam3.Dockerfile), its example rgbd_tum, run unmodified under xvfb-run.

Both containers: no network, the data mounted read-only, at most 2 CPUs (--cpus 2), the process
at nice 19, OMP_NUM_THREADS=2, CUDA_VISIBLE_DEVICES empty, no --gpus, named recon-rgbdslam-*.
"""

from __future__ import annotations

import json
import os
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path

from conventions import ORBSLAM3_COMMIT, PANGOLIN_COMMIT

RTABMAP_REPO = "introlab3it/rtabmap"
RTABMAP_TAG = "jammy"
RTABMAP_DIGEST = "sha256:2ab3bd258ed96c55916659a00f931a3bda2d9dc17af60ed2e8f4e8bb6664aed5"
RTABMAP_VERSION = "0.24.5"
RTABMAP_PARAMS = (("Rtabmap/CreateIntermediateNodes", "true"),)

ORBSLAM3_IMAGE = f"recon-rgbdslam-orbslam3:v1.0-{ORBSLAM3_COMMIT[:7]}-nonative"
ORBSLAM3_TUM_SETTINGS = "/opt/ORB_SLAM3/Examples/RGB-D/TUM2.yaml"
ORBSLAM3_VOCABULARY = "/opt/ORB_SLAM3/Vocabulary/ORBvoc.txt"
ORBSLAM3_BIN = "/opt/ORB_SLAM3/Examples/RGB-D/rgbd_tum"
UBUNTU_BASE = "ubuntu:22.04@sha256:74b12b11ffa550fba1929ad4d8d16533c34f6612728469671afba1b03b66881c"

HERE = Path(__file__).resolve().parent
DOCKERFILE = HERE / "docker" / "orbslam3.Dockerfile"

CPUS = "2"
LIMITS_ENV = (("OMP_NUM_THREADS", "2"), ("CUDA_VISIBLE_DEVICES", ""), ("HOME", "/tmp"))


def container_name(system: str, dataset: str, sequence: str, tag: str = "") -> str:
    n = f"recon-rgbdslam-{system}-{dataset}-{sequence}" + (f"-{tag}" if tag else "")
    return n.replace("_", "-")


def docker_base(name: str, mounts: list[tuple[Path, bool]], extra_env: tuple = (), workdir: Path | None = None) -> list[str]:
    cmd = ["docker", "run", "--rm", "--name", name, "--network", "none", "--cpus", CPUS,
           "--user", f"{os.getuid()}:{os.getgid()}"]
    for k, v in LIMITS_ENV + tuple(extra_env):
        cmd += ["-e", f"{k}={v}"]
    for path, ro in mounts:
        cmd += ["-v", f"{path}:{path}" + (":ro" if ro else "")]
    if workdir is not None:
        cmd += ["-w", str(workdir)]
    return cmd


def rtabmap_command(name: str, data: Path, view: Path, raw: Path) -> list[str]:
    cmd = docker_base(name, [(data, True), (view, False), (raw, False)])
    cmd += [f"{RTABMAP_REPO}@{RTABMAP_DIGEST}", "nice", "-n", "19", "rtabmap-rgbd_dataset",
            "--output", str(raw), "--output_name", "rtabmap"]
    for k, v in RTABMAP_PARAMS:
        cmd += [f"--{k}", v]
    return cmd + [str(view)]


def rtabmap_export_command(name: str, raw: Path) -> list[str]:
    """A diagnostic, never the scored trajectory: the poses RTAB-Map's own rtabmap-export finds in
    the run's database (--poses --poses_format 1, as rtabmap-rgbd_dataset writes them; --opt 2:
    the optimised poses saved in the database). rtabmap-rgbd_dataset's export refuses a graph
    whose node and stamp counts differ ("stamps and poses maps should have the same size", TUM
    pioneer_slam and pioneer_slam3), and the database cannot stand in for it: with --opt 2 it
    holds only the 1 Hz nodes (49-68 per sequence here, up to 4.5 cm from the tool's own poses),
    and --opt 0 optimises the graph connected to the first node, where the tool optimises the
    map holding the last one (Rtabmap::getGraph -> optimizeCurrentMap(last id))."""
    return docker_base(name, [(raw, False)]) + [f"{RTABMAP_REPO}@{RTABMAP_DIGEST}", "nice", "-n", "19", "rtabmap-export",
                                                 "--poses", "--poses_format", "1", "--opt", "2", "--output", "rtabmap_export",
                                                 "--output_dir", str(raw), str(raw / "rtabmap.db")]


def rtabmap_params_command(name: str, raw: Path) -> list[str]:
    """The parameters stored in the run's database, in INI format (rtabmap's --params with a
    database path)."""
    return docker_base(name, [(raw, False)]) + [f"{RTABMAP_REPO}@{RTABMAP_DIGEST}", "rtabmap-rgbd_dataset", "--params", str(raw / "rtabmap.db")]


def orbslam3_command(name: str, data: Path, view: Path, raw: Path, settings: str) -> list[str]:
    """rgbd_tum under xvfb-run. --init: as the container's PID 1, xvfb-run never saw Xvfb's
    ready signal and waited forever (2026-11-14); stdbuf -oL: rgbd_tum's log reaches run.log
    line by line instead of at exit."""
    cmd = docker_base(name, [(data, True), (view, True), (raw, False)], (("LP_NUM_THREADS", "2"),), workdir=raw)
    cmd.insert(cmd.index("--rm") + 1, "--init")
    return cmd + [ORBSLAM3_IMAGE, "nice", "-n", "19", "xvfb-run", "-a", "-s", "-screen 0 1280x1024x24",
                  "stdbuf", "-oL", "-eL", ORBSLAM3_BIN, ORBSLAM3_VOCABULARY, settings, str(view), str(view / "associations.txt")]


def orbslam3_settings(dataset: str, view: Path) -> str:
    return ORBSLAM3_TUM_SETTINGS if dataset == "tum" else str(view / "orbslam3.yaml")


def image_record(ref: str) -> dict:
    out = subprocess.run(["docker", "image", "inspect", ref, "--format", "{{json .}}"], capture_output=True, text=True)
    if out.returncode != 0:
        raise SystemExit(f"docker image {ref} not found: {out.stderr.strip()}")
    info = json.loads(out.stdout)
    return {"ref": ref, "id": info["Id"], "repo_digests": info.get("RepoDigests") or [], "created": info.get("Created")}


def run_logged(cmd: list[str], log: Path) -> tuple[int, float]:
    """Run a command, its stdout and stderr into `log`; returns (exit status, wall seconds)."""
    t0 = time.monotonic()
    with open(log, "w") as f:
        f.write("$ " + " ".join(cmd) + "\n")
        f.flush()
        p = subprocess.run(cmd, stdout=f, stderr=subprocess.STDOUT)
    return p.returncode, time.monotonic() - t0


def git_head(path: Path) -> str:
    out = subprocess.run(["git", "-C", str(path), "rev-parse", "HEAD"], capture_output=True, text=True)
    return out.stdout.strip() if out.returncode == 0 else ""


def build_orbslam3(src: Path, log: Path) -> dict:
    """Build the ORB-SLAM3 image from src (holding ORB_SLAM3 and Pangolin at the pinned commits)."""
    for sub, want in (("ORB_SLAM3", ORBSLAM3_COMMIT), ("Pangolin", PANGOLIN_COMMIT)):
        have = git_head(src / sub)
        if have != want:
            raise SystemExit(f"{src / sub} is at {have or 'no commit'}, expected {want}")
        dirty = subprocess.run(["git", "-C", str(src / sub), "status", "--porcelain", "--untracked-files=no"],
                               capture_output=True, text=True).stdout.strip()
        if dirty:
            raise SystemExit(f"{src / sub} has local changes: {dirty.splitlines()[:3]}")
    cmd = ["docker", "build", "--progress", "plain", "-f", str(DOCKERFILE), "-t", ORBSLAM3_IMAGE, str(src)]
    status, secs = run_logged(cmd, log)
    if status != 0:
        raise SystemExit(f"docker build failed ({status}); log: {log}")
    return {"image": image_record(ORBSLAM3_IMAGE), "command": cmd, "seconds": secs,
            "orbslam3_commit": ORBSLAM3_COMMIT, "pangolin_commit": PANGOLIN_COMMIT, "base": UBUNTU_BASE}


def convert_command(name: str, data: Path, view: Path, jobfile: Path, workers: int = 2) -> list[str]:
    """Replica's depth conversion (views.convert_jobs) in the official Ubuntu image, with this
    tool and its Python environment mounted read-only: a host process at nice 19 shares the login
    slice with every other job of the user and converted about one frame a second (2026-11-14,
    load ~210 on 16 CPUs); in a container it gets the container's CPU share, still capped at
    --cpus 2 and nice 19."""
    py_env = Path(sys.prefix)
    py_base = Path(sys.base_prefix).parent  # uv's python directory, where the venv's interpreter links
    cmd = docker_base(name, [(data, True), (view, False), (HERE, True), (py_env, True), (py_base, True)])
    return cmd + [UBUNTU_BASE, "nice", "-n", "19", sys.executable, "-I", str(HERE / "rgbd_slam.py"),
                  "convert-depth", str(jobfile), "--workers", str(workers)]


def convert_in_container(jobs: list[list], name: str, data: Path, view: Path) -> dict:
    jobfile = view / "convert_jobs.json"
    jobfile.write_text(json.dumps(jobs) + "\n")
    cmd = convert_command(name, data, view, jobfile)
    status, secs = run_logged(cmd, view / "convert.log")
    if status != 0:
        raise SystemExit(f"depth conversion failed ({status}); log: {view / 'convert.log'}")
    return {"command": cmd, "seconds": secs, "frames": len(jobs)}


def reported_times(system: str, log: str) -> dict:
    """The run's own timing lines: rtabmap-rgbd_dataset's "Total time=%fs", rgbd_tum's
    "median tracking time: " and "mean tracking time: " (seconds per frame)."""
    pats = {"rtabmap": {"total_s": r"Total time=([\d.eE+-]+)s"},
            "orbslam3": {"median_tracking_s": r"median tracking time: ([\d.eE+-]+)",
                         "mean_tracking_s": r"mean tracking time: ([\d.eE+-]+)"}}[system]
    out = {}
    for k, pat in pats.items():
        m = re.findall(pat, log)
        out[k] = float(m[-1]) if m else None
    # Log lines that say the trajectory may be in pieces (counted, for the report).
    events = {"rtabmap": {"odometry_lost_frames": r"odom\(quality=0/", "odometry_resets": r"Odometry is reset",
                          "loop_closures": r"^Iteration \d+/\d+:.* \*$"},
              "orbslam3": {"maps_created": r"Creation of new map with id", "fail_to_track_local_map": r"Fail to track local map!",
                           "loop_or_merge": r"Loop detected|Merge detected|PR: Loop detected"}}[system]
    out["log_events"] = {k: len(re.findall(pat, log, flags=re.M)) for k, pat in events.items()}
    return out


def collect(system: str, raw: Path) -> Path:
    """The system's own trajectory file in raw/: rtabmap-rgbd_dataset's rtabmap_poses.txt,
    ORB-SLAM3's CameraTrajectory.txt (rtabmap_export_command says why nothing stands in for it)."""
    p = raw / ("rtabmap_poses.txt" if system == "rtabmap" else "CameraTrajectory.txt")
    if not p.exists():
        raise SystemExit(f"{system} wrote no trajectory ({p} missing); see {raw}/run.log")
    return p


def copy_raw(src: Path, dst: Path) -> None:
    shutil.copyfile(src, dst)
