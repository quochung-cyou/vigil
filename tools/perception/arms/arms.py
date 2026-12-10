"""Pretrained comparison arms for the real-data gate (#104): P1 (RTMDet + RTMPose,
OpenMMLab), P2 (torchvision Keypoint R-CNN), P3 (MediaPipe Pose Landmarker).

Pre-registered in docs/results/perception_realdata_preregistration.md (sections 2
and 10). Internal diagnostic only: never a product claim. CPU only.

Each arm reads the product's own 320 x 180 8-bit grey frames (the same pixels
VigilNet sees), replicates grey to 3 channels, and writes one JSON line per frame:
    {"i": frame index, "ms": inference ms, "people": [{"score", "bbox": [x0, y0, x1, y1],
     "keypoints": [[x, y, c], ...]}]}
in frame pixels, keypoints in the model's own joint order (COCO-17 for P1 and P2,
MediaPipe's 33 for P3). The Rust scorer (vigil-perception-lab realdata) applies
rule R to these lines.

    PY=~/tools/venvs/vigil-arms/bin/python   (Python 3.12; tools/perception/arms/requirements.txt)
    $PY -I tools/perception/arms/arms.py fetch [--models DIR]
    $PY -I tools/perception/arms/arms.py run  --arm p1|p2|p3 --frames F.u8 --out OUT.jsonl [--limit N] [--threads 8]
    $PY -I tools/perception/arms/arms.py time --arm p1|p2|p3 --frames F.u8 [--limit 100] [--threads 8]
    $PY -I tools/perception/arms/arms.py --check     self-test (no models, no data)

Model files go to ~/tools/models/vigil-arms (outside the repository), one new
directory per file, fetched from the official locations in models.json and
checked against its sha256 pins.
"""

import argparse
import hashlib
import json
import os
import sys
import time
import urllib.request
import zipfile
from pathlib import Path

import numpy as np

HERE = Path(__file__).resolve().parent
MODELS_JSON = HERE / "models.json"
DEFAULT_MODELS = Path.home() / "tools" / "models" / "vigil-arms"
W, H = 320, 180
ARMS = ("p1", "p2", "p3")


def sha256(path: Path) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        while chunk := f.read(1 << 20):
            h.update(chunk)
    return h.hexdigest()


def safe_extract(zpath: Path, dest: Path) -> None:
    """Extract a zip into dest, refusing any member that would land outside it."""
    dest = dest.resolve()
    with zipfile.ZipFile(zpath) as z:
        for m in z.infolist():
            target = (dest / m.filename).resolve()
            if dest != target and dest not in target.parents:
                raise SystemExit(f"{zpath.name}: member {m.filename!r} escapes the extraction directory")
        z.extractall(dest)


def fetch(models: Path) -> int:
    spec = json.loads(MODELS_JSON.read_text())["files"]
    bad = 0
    for name, f in spec.items():
        d = models / name
        d.mkdir(parents=True, exist_ok=True)
        out = d / f["url"].rsplit("/", 1)[1]
        if not out.exists():
            part = out.with_name(out.name + ".part")
            with urllib.request.urlopen(f["url"], timeout=600) as r, open(part, "wb") as w:
                while chunk := r.read(1 << 20):
                    w.write(chunk)
            part.rename(out)
        got = sha256(out)
        if f["sha256"] and got != f["sha256"]:
            print(f"{name}: sha256 {got} differs from the pin {f['sha256']}", file=sys.stderr)
            bad += 1
            continue
        if out.suffix == ".zip" and not (d / "x").exists():
            safe_extract(out, d / "x")
        print(f"{name}: {out} sha256 {got}{'' if f['sha256'] else ' (not pinned yet)'}")
    return 1 if bad else 0


def read_frames(path: Path, limit: int | None) -> np.ndarray:
    raw = np.memmap(path, dtype=np.uint8, mode="r")
    if raw.size % (W * H):
        raise SystemExit(f"{path}: {raw.size} bytes is not a whole number of {W}x{H} frames")
    frames = raw.reshape(-1, H, W)
    return frames[:limit] if limit else frames


def to_rgb(gray: np.ndarray) -> np.ndarray:
    """Grey replicated to 3 channels (H, W, 3), uint8."""
    return np.repeat(gray[:, :, None], 3, axis=2)


def limit_cpus(threads: int) -> None:
    """At most `threads` CPUs for this process and its pools (the engineering review's CPU rule)."""
    allowed = sorted(os.sched_getaffinity(0))
    os.sched_setaffinity(0, allowed[:threads])
    for v in ("OMP_NUM_THREADS", "MKL_NUM_THREADS", "OPENBLAS_NUM_THREADS"):
        os.environ[v] = str(threads)
    now = os.nice(0)
    if now < 19:
        os.nice(19 - now)


# P1: OpenMMLab RTMDet-nano + RTMPose-m (Body7), ONNX SDK exports, run as the
# bundles' pipeline.json describe (their onnxruntime path, without mmcv).

DET_SIZE = 320
DET_MEAN = np.array([103.53, 116.28, 123.675], np.float32)  # pipeline.json, to_rgb false
DET_STD = np.array([57.375, 57.12, 58.395], np.float32)
DET_PAD = 114
DET_SCORE_THR = 0.05  # the SDK's own post-processing threshold
POSE_W, POSE_H = 192, 256
POSE_PADDING = 1.25
POSE_MEAN = np.array([123.675, 116.28, 103.53], np.float32)  # pipeline.json, to_rgb true
POSE_STD = np.array([58.395, 57.12, 57.375], np.float32)
SIMCC_SPLIT = 2.0
PERSON_SCORE_MIN = 0.5  # rule R's person threshold (realdata.rs PERSON_SCORE_MIN)


def det_preprocess(rgb: np.ndarray) -> tuple[np.ndarray, float]:
    """Resize keeping the ratio to fit 320 x 320, pad bottom/right with 114, normalise; NCHW."""
    import cv2

    h, w = rgb.shape[:2]
    s = min(DET_SIZE / w, DET_SIZE / h)
    rw, rh = round(w * s), round(h * s)
    img = cv2.resize(rgb, (rw, rh), interpolation=cv2.INTER_LINEAR) if (rw, rh) != (w, h) else rgb
    pad = np.full((DET_SIZE, DET_SIZE, 3), DET_PAD, np.uint8)
    pad[:rh, :rw] = img[:, :, ::-1]  # the detector reads BGR
    x = (pad.astype(np.float32) - DET_MEAN) / DET_STD
    return x.transpose(2, 0, 1)[None], s


def det_postprocess(dets: np.ndarray, labels: np.ndarray, s: float, w: int, h: int) -> list[tuple[float, list[float]]]:
    """(score, [x0, y0, x1, y1]) of person detections in frame pixels, best first."""
    out = []
    for d, lab in zip(dets.reshape(-1, 5), labels.reshape(-1)):
        if int(lab) != 0 or d[4] < DET_SCORE_THR:
            continue
        b = [float(np.clip(d[0] / s, 0, w)), float(np.clip(d[1] / s, 0, h)), float(np.clip(d[2] / s, 0, w)), float(np.clip(d[3] / s, 0, h))]
        out.append((float(d[4]), b))
    return sorted(out, key=lambda t: -t[0])


def pose_center_scale(bbox: list[float]) -> tuple[np.ndarray, np.ndarray]:
    """TopDownGetBboxCenterScale (padding 1.25), then the aspect fix of TopDownAffine."""
    x0, y0, x1, y1 = bbox
    c = np.array([(x0 + x1) / 2, (y0 + y1) / 2], np.float32)
    sw, sh = (x1 - x0) * POSE_PADDING, (y1 - y0) * POSE_PADDING
    aspect = POSE_W / POSE_H
    if sw > sh * aspect:
        sh = sw / aspect
    else:
        sw = sh * aspect
    return c, np.array([sw, sh], np.float32)


def pose_warp(c: np.ndarray, scale: np.ndarray) -> np.ndarray:
    """The 2 x 3 affine from frame pixels to the 192 x 256 input (no rotation)."""
    k = POSE_W / scale[0]
    return np.array([[k, 0, POSE_W / 2 - k * c[0]], [0, k, POSE_H / 2 - k * c[1]]], np.float32)


def simcc_decode(sx: np.ndarray, sy: np.ndarray, c: np.ndarray, scale: np.ndarray) -> list:
    """SimCCLabel decode (split 2.0, no normalisation): each joint's argmax, its value the
    smaller of the two maxima, and the joint absent (None) where that value is <= 0, as
    mmpose's get_simcc_maximum marks it. Then back to frame pixels."""
    out = []
    for jx, jy in zip(sx.reshape(sx.shape[-2], -1), sy.reshape(sy.shape[-2], -1)):
        vx, vy = float(jx.max()), float(jy.max())
        v = min(vx, vy)
        if v <= 0:
            out.append(None)
            continue
        u = np.array([jx.argmax(), jy.argmax()], np.float32) / SIMCC_SPLIT
        p = u / np.array([POSE_W, POSE_H], np.float32) * scale + c - scale / 2
        out.append([float(p[0]), float(p[1]), v])
    return out


class ArmP1:
    skeleton = "coco17"

    def __init__(self, models: Path, threads: int):
        import onnxruntime as ort

        o = ort.SessionOptions()
        o.intra_op_num_threads, o.inter_op_num_threads = threads, 1
        det = models / "p1-det" / "x" / "rtmpose-ort" / "rtmdet-nano" / "end2end.onnx"
        pose = next((models / "p1-pose" / "x").rglob("end2end.onnx"))
        self.det = ort.InferenceSession(str(det), o, providers=["CPUExecutionProvider"])
        self.pose = ort.InferenceSession(str(pose), o, providers=["CPUExecutionProvider"])

    def __call__(self, gray: np.ndarray) -> list[dict]:
        import cv2

        rgb = to_rgb(gray)
        x, s = det_preprocess(rgb)
        dets, labels = self.det.run(None, {self.det.get_inputs()[0].name: x})[:2]
        boxes = det_postprocess(dets, labels, s, W, H)
        # Rule R reads only the top person, so the pose runs on the best box at or above its threshold.
        top = [b for b in boxes if b[0] >= PERSON_SCORE_MIN][:1]
        people = [{"score": sc, "bbox": b, "keypoints": None} for sc, b in boxes]
        for k, (sc, b) in enumerate(top):
            c, scale = pose_center_scale(b)
            crop = cv2.warpAffine(rgb, pose_warp(c, scale), (POSE_W, POSE_H), flags=cv2.INTER_LINEAR)
            inp = ((crop.astype(np.float32) - POSE_MEAN) / POSE_STD).transpose(2, 0, 1)[None]
            sx, sy = self.pose.run(None, {self.pose.get_inputs()[0].name: inp})[:2]
            people[k]["keypoints"] = simcc_decode(sx[0], sy[0], c, scale)
        return people


class ArmP2:
    """torchvision Keypoint R-CNN ResNet-50 FPN, COCO_V1 weights, default settings."""

    skeleton = "coco17"

    def __init__(self, models: Path, threads: int):
        import torch
        from torchvision.models.detection import keypointrcnn_resnet50_fpn

        torch.set_num_threads(threads)
        self.torch = torch
        self.m = keypointrcnn_resnet50_fpn(weights=None, weights_backbone=None)
        self.m.load_state_dict(torch.load(models / "p2" / "keypointrcnn_resnet50_fpn_coco-fc266e95.pth", map_location="cpu"))
        self.m.eval()

    def __call__(self, gray: np.ndarray) -> list[dict]:
        t = self.torch.from_numpy(to_rgb(gray).transpose(2, 0, 1).astype(np.float32) / 255.0)
        with self.torch.inference_mode():
            r = self.m([t])[0]
        people = []
        for b, sc, kp, ks in zip(r["boxes"], r["scores"], r["keypoints"], r["keypoints_scores"]):
            # keypoints_scores are heatmap logits (roi_heads.heatmaps_to_keypoints); every joint is reported.
            people.append({
                "score": float(sc),
                "bbox": [float(v) for v in b],
                "keypoints": [[float(k[0]), float(k[1]), float(s)] for k, s in zip(kp, ks)],
            })
        return people


class ArmP3:
    """MediaPipe Pose Landmarker (full), IMAGE mode, default options (one pose, 0.5 gates)."""

    skeleton = "mediapipe33"

    def __init__(self, models: Path, threads: int):
        import mediapipe as mp
        from mediapipe.tasks.python import BaseOptions, vision

        self.mp = mp
        opts = vision.PoseLandmarkerOptions(
            base_options=BaseOptions(model_asset_path=str(models / "p3" / "pose_landmarker_full.task")),
            running_mode=vision.RunningMode.IMAGE,
        )
        self.lm = vision.PoseLandmarker.create_from_options(opts)

    def close(self) -> None:
        # Closed explicitly: left to interpreter exit, MediaPipe's dispatcher raises.
        self.lm.close()

    def __call__(self, gray: np.ndarray) -> list[dict]:
        img = self.mp.Image(image_format=self.mp.ImageFormat.SRGB, data=np.ascontiguousarray(to_rgb(gray)))
        r = self.lm.detect(img)
        people = []
        for pose in r.pose_landmarks:
            kps = [[float(p.x * W), float(p.y * H), float(p.visibility)] for p in pose]
            xs, ys = [k[0] for k in kps], [k[1] for k in kps]
            # No per-pose score: a returned pose passed the landmarker's own 0.5 gates.
            people.append({
                "score": 1.0,
                "bbox": [max(0.0, min(xs)), max(0.0, min(ys)), min(float(W), max(xs)), min(float(H), max(ys))],
                "keypoints": kps,
            })
        return people


def make_arm(name: str, models: Path, threads: int):
    return {"p1": ArmP1, "p2": ArmP2, "p3": ArmP3}[name](models, threads)


def close_arm(arm) -> None:
    if hasattr(arm, "close"):
        arm.close()


def run(a) -> int:
    limit_cpus(a.threads)
    arm = make_arm(a.arm, a.models, a.threads)
    frames = read_frames(a.frames, a.limit)
    with open(a.out, "w") as f:
        for i, g in enumerate(frames):
            t0 = time.perf_counter()
            people = arm(np.asarray(g))
            ms = (time.perf_counter() - t0) * 1e3
            f.write(json.dumps({"i": i, "ms": round(ms, 2), "people": people}) + "\n")
    close_arm(arm)
    print(f"{a.arm}: {len(frames)} frames -> {a.out}")
    return 0


def timing(a) -> int:
    limit_cpus(a.threads)
    arm = make_arm(a.arm, a.models, a.threads)
    every = read_frames(a.frames, None)
    # Frames spread evenly over the file, so the sample is not one scene's run.
    frames = every[np.linspace(0, len(every) - 1, min(a.limit or 100, len(every))).astype(int)]
    for g in frames[:2]:
        arm(np.asarray(g))  # warm-up (lazy initialisation), not timed
    wall, cpu = [], []
    for g in frames:
        t0, c0 = time.perf_counter(), time.process_time()
        arm(np.asarray(g))
        wall.append((time.perf_counter() - t0) * 1e3)
        cpu.append((time.process_time() - c0) * 1e3)
    close_arm(arm)
    wall.sort()
    cpu.sort()
    out = {
        "arm": a.arm,
        "frames": len(frames),
        "threads": a.threads,
        "cpus": len(os.sched_getaffinity(0)),
        "nice": os.nice(0),
        "wall_ms_median": round(wall[len(wall) // 2], 1),
        "wall_ms_p90": round(wall[int(0.9 * (len(wall) - 1))], 1),
        "cpu_ms_median": round(cpu[len(cpu) // 2], 1),
        "loadavg_1m": os.getloadavg()[0],
    }
    print(json.dumps(out))
    return 0


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("cmd", nargs="?", choices=("fetch", "run", "time"))
    ap.add_argument("--check", action="store_true")
    ap.add_argument("--models", type=Path, default=DEFAULT_MODELS)
    ap.add_argument("--arm", choices=ARMS)
    ap.add_argument("--frames", type=Path)
    ap.add_argument("--out", type=Path)
    ap.add_argument("--limit", type=int)
    ap.add_argument("--threads", type=int, default=8)
    a = ap.parse_args(argv)
    if a.check:
        import unittest

        sys.path.insert(0, str(HERE))
        suite = unittest.defaultTestLoader.loadTestsFromName("test_arms")
        return 0 if unittest.TextTestRunner(verbosity=1).run(suite).wasSuccessful() else 1
    if a.cmd == "fetch":
        return fetch(a.models)
    if not (a.arm and a.frames):
        ap.error(f"{a.cmd} needs --arm and --frames")
    if a.cmd == "run":
        if not a.out:
            ap.error("run needs --out")
        return run(a)
    return timing(a)


if __name__ == "__main__":
    sys.exit(main())
