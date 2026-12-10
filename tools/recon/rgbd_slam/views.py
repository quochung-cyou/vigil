"""The input view both systems read: one directory per sequence, outside data/.

    <view>/rgb_sync/<name>      colour images (symbolic links into data/)
    <view>/depth_sync/<name>    depth images (links into data/, or converted copies, see below)
    <view>/groundtruth.txt      only when asked for (RTAB-Map's own RMSE); TUM format, system stamps
    <view>/rtabmap_calib.yaml   RTAB-Map's calibration, for the datasets its tool has none for
    <view>/associations.txt     the frame list in TUM's associate.py output format (ORB-SLAM3)
    <view>/orbslam3.yaml        ORB-SLAM3's settings, for the datasets it ships none for
    <view>/view.json            how the view was made, frame by frame

This is the layout rtabmap-rgbd_dataset reads ("rgb_sync and depth_sync folders", synchronised
with matlabbe's associate.py, which moves rgb/<name> to rgb_sync/<name> and depth/<name> to
depth_sync/<name>), so RTAB-Map's tool runs on it unchanged; ORB-SLAM3's rgbd_tum reads the
same files through associations.txt. Both systems therefore get exactly the same frames.

Colour and depth of ICL-NUIM and TUM are linked as they are. Replica's depth is in units of
1/6553.5 m and rtabmap-rgbd_dataset divides depth by a fixed 5 (TUM's 5000 per metre, giving
mm), so Replica's depth is rewritten at 5000 per metre (rounded; at most 0.1 mm off) and both
systems read that copy. ICL-NUIM and Replica frames are named by their system stamp
(STAMP_BASE_S + index / rate), since RTAB-Map takes the stamp from the colour file's name.
"""

from __future__ import annotations

import json
import os
from pathlib import Path

import numpy as np
from PIL import Image

from conventions import DatasetSpec, Intrinsics, sequence_dir_name, spec
from datasets import Frame, Sequence, write_tum_poses

RTABMAP_DEPTH_PER_METRE = 5000.0  # rtabmap-rgbd_dataset: depthFactor = 5.0 (value / 5 = mm)
OPTICAL_ROTATION = (0, 0, 1, 0, -1, 0, 0, 0, 0, -1, 0, 0)  # rtabmap-rgbd_dataset's opticalRotation


def frame_name(seq: Sequence, f: Frame, kind: str) -> str:
    """The file name a frame gets in the view: TUM keeps the dataset's names (matlabbe's
    associate.py keeps them); the index-keyed data are named by the system stamp."""
    src = f.rgb if kind == "rgb" else f.depth
    if seq.dataset == "tum":
        return src.name
    return f"{f.stamp:.6f}{src.suffix}"


def convert_depth(src: Path, dst: Path, per_metre_in: float, per_metre_out: float) -> None:
    with Image.open(src) as im:
        a = np.asarray(im)
    if a.ndim != 2 or a.dtype not in (np.uint16, np.int32):
        raise ValueError(f"{src}: not a 16-bit depth image")
    out = np.rint(a.astype(np.float64) * (per_metre_out / per_metre_in))
    if out.max() > 65535:
        raise ValueError(f"{src}: depth beyond 16 bits after conversion")
    # Written beside the view's depth_sync, then moved in: a cut-short write never sits among the
    # images a system lists.
    tmp_dir = dst.parent.with_name(dst.parent.name + ".tmp")
    tmp_dir.mkdir(exist_ok=True)
    tmp = tmp_dir / dst.name
    # zlib level 1: lossless like the default 6, a quarter of its CPU time on a 1200 x 680 frame.
    Image.fromarray(out.astype(np.uint16)).save(tmp, compress_level=1)
    tmp.replace(dst)


def calib_yaml(k: Intrinsics, name: str = "rtabmap_calib") -> str:
    """RTAB-Map's calibration file, in the ROS format CameraModel::save writes
    (rtabmap-camera-model-save), with rtabmap-rgbd_dataset's optical local transform."""
    def mat(rows, cols, vals):
        return f"   rows: {rows}\n   cols: {cols}\n   data: [ " + ", ".join(repr(float(v)) for v in vals) + " ]\n"
    kk = (k.fx, 0, k.cx, 0, k.fy, k.cy, 0, 0, 1)
    p = (k.fx, 0, k.cx, 0, 0, k.fy, k.cy, 0, 0, 0, 1, 0)
    return (
        "%YAML:1.0\n---\n"
        f"camera_name: {name}\n"
        f"image_width: {k.width}\n"
        f"image_height: {k.height}\n"
        "camera_matrix:\n" + mat(3, 3, kk)
        + "distortion_coefficients:\n" + mat(1, 5, (0, 0, 0, 0, 0))
        + "distortion_model: plumb_bob\n"
        + "rectification_matrix:\n" + mat(3, 3, (1, 0, 0, 0, 1, 0, 0, 0, 1))
        + "projection_matrix:\n" + mat(3, 4, p)
        + "local_transform:\n" + mat(3, 4, OPTICAL_ROTATION)
    )


def orbslam3_yaml(k: Intrinsics, depth_per_metre: float, fps: float) -> str:
    """ORB-SLAM3 settings for a dataset it ships none for [D]: TUM2.yaml's file (orbslam3-tum2),
    every non-camera value kept, the camera replaced by the dataset's pinhole model without
    distortion and its depth factor."""
    return f"""%YAML:1.0

# Written by tools/recon/rgbd_slam/views.py from ORB_SLAM3 v1.0's Examples/RGB-D/TUM2.yaml [D]:
# the camera is the dataset's own (conventions.py), every other value is TUM2.yaml's.
File.version: "1.0"

Camera.type: "PinHole"

Camera1.fx: {k.fx:.6f}
Camera1.fy: {k.fy:.6f}
Camera1.cx: {k.cx:.6f}
Camera1.cy: {k.cy:.6f}

Camera1.k1: 0.0
Camera1.k2: 0.0
Camera1.p1: 0.0
Camera1.p2: 0.0
Camera1.k3: 0.0

Camera.width: {k.width}
Camera.height: {k.height}

Camera.fps: {fps:g}

Camera.RGB: 1

Stereo.ThDepth: 40.0
Stereo.b: 0.0767

RGBD.DepthMapFactor: {depth_per_metre:.1f}

ORBextractor.nFeatures: 1000
ORBextractor.scaleFactor: 1.2
ORBextractor.nLevels: 8
ORBextractor.iniThFAST: 20
ORBextractor.minThFAST: 7

Viewer.KeyFrameSize: 0.05
Viewer.KeyFrameLineWidth: 1.0
Viewer.GraphLineWidth: 0.9
Viewer.PointSize: 2.0
Viewer.CameraSize: 0.08
Viewer.CameraLineWidth: 3.0
Viewer.ViewpointX: 0.0
Viewer.ViewpointY: -0.7
Viewer.ViewpointZ: -1.8
Viewer.ViewpointF: 500.0
"""


def _link(target: Path, link: Path) -> None:
    if link.is_symlink() or link.exists():
        if link.is_symlink() and Path(os.readlink(link)) == target:
            return
        raise SystemExit(f"{link} exists and is not a link to {target}: use a fresh view directory")
    link.symlink_to(target)


def convert_jobs(jobs: list[list], workers: int = 1) -> int:
    """Run depth conversions [src, dst, per_metre_in, per_metre_out] (skipping finished ones),
    in `workers` processes [D: at most 2, the evaluation's thread budget]; returns how many ran."""
    todo = [j for j in jobs if not Path(j[1]).exists()]
    if workers <= 1 or len(todo) < 2:
        for src, dst, a, b in todo:
            convert_depth(Path(src), Path(dst), a, b)
        return len(todo)
    from multiprocessing import get_context
    with get_context("spawn").Pool(min(workers, 2)) as pool:
        pool.starmap(_convert_job, todo, chunksize=8)
    return len(todo)


def _convert_job(src: str, dst: str, a: float, b: float) -> None:
    convert_depth(Path(src), Path(dst), a, b)


def host_converter(jobs: list[list]) -> None:
    convert_jobs(jobs, 1)


def build(seq: Sequence, frames: list[Frame], gt: dict, view_root: Path, with_gt: bool,
          suffix: str = "", converter=host_converter) -> Path:
    """Write (or complete) the view of `frames` under view_root; returns the view directory.
    Depth that needs converting is handed to `converter` as one list of jobs (convert_jobs)."""
    ds: DatasetSpec = spec(seq.dataset)
    view = view_root / seq.dataset / (sequence_dir_name(seq.dataset, seq.name) + suffix)
    (view / "rgb_sync").mkdir(parents=True, exist_ok=True)
    (view / "depth_sync").mkdir(parents=True, exist_ok=True)
    convert = ds.depth_per_metre != RTABMAP_DEPTH_PER_METRE
    table, assoc, jobs = [], [], []
    for f in frames:
        rn, dn = frame_name(seq, f, "rgb"), frame_name(seq, f, "depth")
        if seq.dataset != "tum":
            dn = f"{f.stamp:.6f}.png"
        _link(f.rgb.resolve(), view / "rgb_sync" / rn)
        dpath = view / "depth_sync" / dn
        if convert:
            if not dpath.exists():
                jobs.append([str(f.depth), str(dpath), ds.depth_per_metre, RTABMAP_DEPTH_PER_METRE])
        else:
            _link(f.depth.resolve(), dpath)
        depth_stamp = float(f.depth.stem) if seq.dataset == "tum" else f.stamp
        assoc.append(f"{f.stamp:.6f} rgb_sync/{rn} {depth_stamp:.6f} depth_sync/{dn}")
        table.append({"index": f.index, "stamp": f.stamp, "gt_key": f.gt_key, "rgb": str(f.rgb), "depth": str(f.depth),
                      "rgb_view": f"rgb_sync/{rn}", "depth_view": f"depth_sync/{dn}"})
    if jobs:
        converter(jobs)
        missing = [j[1] for j in jobs if not Path(j[1]).exists()]
        if missing:
            raise SystemExit(f"depth conversion left {len(missing)} frames unwritten, e.g. {missing[0]}")
    # A view is written for one frame list: a leftover file from another would be read too.
    for sub in ("rgb_sync", "depth_sync"):
        names = {p.name for p in (view / sub).iterdir()}
        want = {Path(t[f"{sub.split('_')[0]}_view"]).name for t in table}
        if names != want:
            raise SystemExit(f"{view / sub} holds files of another frame list: use a fresh view directory")
    (view / "associations.txt").write_text("\n".join(assoc) + "\n")
    gt_file = view / "groundtruth.txt"
    if with_gt:
        if seq.dataset == "tum":
            _link(seq.gt_path.resolve(), gt_file)
        else:
            write_tum_poses(gt_file, [(f.stamp, gt[f.gt_key]) for f in frames if f.gt_key in gt],
                            "ground truth T_wc (optical frame) at the system stamps, written by views.py")
    elif gt_file.exists() or gt_file.is_symlink():
        raise SystemExit(f"{gt_file} exists in a view built without ground truth: use a fresh view directory")
    if seq.dataset != "tum":
        (view / "rtabmap_calib.yaml").write_text(calib_yaml(ds.intrinsics))
        (view / "orbslam3.yaml").write_text(orbslam3_yaml(ds.intrinsics, RTABMAP_DEPTH_PER_METRE if convert else ds.depth_per_metre, ds.rate_hz))
    (view / "view.json").write_text(json.dumps({
        "dataset": seq.dataset,
        "sequence": seq.name,
        "source_root": str(seq.root),
        "frames": len(frames),
        "with_ground_truth": with_gt,
        "depth": ({"converted_from_per_metre": ds.depth_per_metre, "to_per_metre": RTABMAP_DEPTH_PER_METRE,
                   "rounding": "nearest"} if convert else {"linked": True, "per_metre": ds.depth_per_metre}),
        "stamps": ("the colour images' own TUM timestamps" if seq.dataset == "tum"
                   else f"{ds.rate_hz:g} Hz from 1.0 s: stamp = 1.0 + index / {ds.rate_hz:g} ({ds.rate_source})"),
        "table": table,
    }, indent=1) + "\n")
    return view
