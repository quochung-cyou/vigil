"""O1 baseline, step 1: Detectron2 Mask R-CNN R50-FPN 3x (COCO) on the colour image of every
frame the product used, on the CPU (docs/results/recon_eval_preregistration.md, section 4 O1).

Runs in $RECON_DIR/venv-detectron (setup_detectron.sh):

  python -I maskrcnn_detect.py --versions
  python -I maskrcnn_detect.py detect --manifest MANIFEST.json --frames-used FRAMES_USED.json \
      --config CONFIG.yaml --weights MODEL.pkl --out DIR --scale native|800 [--every N] [--limit N] [--threads 2] [--resume]

Amendment 3: the primary reading runs at native resolution (MIN_SIZE_TEST = the frames' height,
no upscaling; MAX_SIZE_TEST unchanged); the scale check at the config's 800 px on every 3rd
keyframe (--every 3) of the 40 listed ARKitScenes scans.

Per frame, the instances of the COCO classes the pre-registration names (COCO_CLASSES) at or
above SCORE_THRESH, as DIR/masks/<frame index>.npz (class names, scores, packed masks), and
DIR/detect.json with each frame's inference time, the totals, the versions and the weights'
sha256. Step 2 (maskrcnn_boxes.py, the main venv) lifts and clusters them.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import numpy as np  # noqa: E402

import manifest as mf  # noqa: E402

# Pre-registered (O1 baseline): "COCO classes used: toilet, sink, potted plant, bed, couch,
# chair, dining table (COCO has no bathtub)", each with the product kind it stands for.
COCO_CLASSES = {
    "toilet": "Toilet", "sink": "Sink", "potted plant": "Plant", "bed": "Bed",
    "couch": "Sofa", "chair": "chair", "dining table": "Table",
}
# [D] Detectron2's demo default (demo/demo.py --confidence-threshold 0.5); the config's own
# SCORE_THRESH_TEST of 0.05 is the COCO-AP setting and would feed the clustering noise.
SCORE_THRESH = 0.5


def sha256(path: Path) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for b in iter(lambda: f.read(1 << 20), b""):
            h.update(b)
    return h.hexdigest()


def pack_masks(masks: np.ndarray) -> tuple[np.ndarray, tuple[int, ...]]:
    """(n, h, w) bool masks as packed bits and their shape."""
    m = np.asarray(masks, dtype=bool)
    return np.packbits(m.reshape(-1)), m.shape


def unpack_masks(bits: np.ndarray, shape) -> np.ndarray:
    n = int(np.prod(shape))
    return np.unpackbits(bits, count=n).astype(bool).reshape(tuple(int(s) for s in shape))


def keep_instances(class_names: list[str], pred_classes: np.ndarray, scores: np.ndarray, thresh: float = SCORE_THRESH) -> np.ndarray:
    """Indices of the instances of the pre-registered COCO classes at or above the threshold."""
    names = [class_names[int(c)] for c in pred_classes]
    return np.array([i for i, (n, s) in enumerate(zip(names, scores)) if n in COCO_CLASSES and s >= thresh], dtype=int)


def select_frames(frames: list[dict], every: int = 1, limit: int = 0) -> list[dict]:
    """Every `every`-th frame in frames_used order, from the first (Amendment 3's scale check)."""
    sel = frames[::max(every, 1)]
    return sel[:limit] if limit else sel


def test_height(frames: list[dict], scale: str) -> int | None:
    """Amendment 3: "native" runs every frame at its own resolution, MIN_SIZE_TEST = the image's
    height, refused unless every frame has that height and it is the short side (no upscaling);
    "800" keeps the config's own MIN_SIZE_TEST (None: unchanged)."""
    if scale == "800":
        return None
    hs = {int(fr["height"]) for fr in frames}
    if len(hs) != 1:
        raise SystemExit(f"native scale needs one frame height, got {sorted(hs)}")
    h = hs.pop()
    if any(int(fr["width"]) < h for fr in frames):
        raise SystemExit("native scale: a frame's height is not its short side (it would be upscaled)")
    return h


def versions() -> dict:
    import detectron2
    import torch

    return {"python": sys.version.split()[0], "torch": torch.__version__, "cuda_available": torch.cuda.is_available(),
            "detectron2": detectron2.__version__, "threads": torch.get_num_threads()}


def cmd_detect(args) -> int:
    os.environ["CUDA_VISIBLE_DEVICES"] = ""
    import torch
    from detectron2.config import get_cfg
    from detectron2.data import MetadataCatalog
    from detectron2.engine import DefaultPredictor
    from PIL import Image

    torch.set_num_threads(args.threads)
    man = mf.load(args.manifest)
    frames = select_frames(mf.frames_used(man, args.frames_used), args.every, args.limit)
    cfg = get_cfg()
    cfg.merge_from_file(args.config)
    cfg.MODEL.WEIGHTS = args.weights
    cfg.MODEL.DEVICE = "cpu"
    cfg.MODEL.ROI_HEADS.SCORE_THRESH_TEST = SCORE_THRESH
    height = test_height(frames, args.scale)
    if height is not None:
        cfg.INPUT.MIN_SIZE_TEST = height
    cfg.freeze()
    names = MetadataCatalog.get(cfg.DATASETS.TEST[0]).thing_classes
    predictor = DefaultPredictor(cfg)
    out = Path(args.out)
    (out / "masks").mkdir(parents=True, exist_ok=True)
    rows = []
    t_all = time.monotonic()
    for fr in frames:
        if args.resume and (out / "masks" / f"{fr['index']}.npz").exists():
            continue
        img = np.asarray(Image.open(mf.resolve(fr, fr["rgb"])).convert("RGB"))
        if img.shape[:2] != (fr["height"], fr["width"]):
            raise SystemExit(f"frame {fr['index']}: image {img.shape[1]}x{img.shape[0]}, manifest {fr['width']}x{fr['height']}")
        t0 = time.monotonic()
        with torch.no_grad():
            inst = predictor(img[:, :, ::-1])["instances"].to("cpu")  # DefaultPredictor takes BGR (cfg.INPUT.FORMAT)
        dt = time.monotonic() - t0
        cls, sc = inst.pred_classes.numpy(), inst.scores.numpy()
        keep = keep_instances(names, cls, sc)
        bits, shape = pack_masks(inst.pred_masks.numpy()[keep] if len(keep) else np.zeros((0,) + img.shape[:2], bool))
        np.savez_compressed(out / "masks" / f"{fr['index']}.npz", classes=np.array([names[int(c)] for c in cls[keep]]),
                            scores=sc[keep].astype(np.float32), bits=bits, shape=np.array(shape))
        rows.append({"index": fr["index"], "seconds": dt, "instances": int(len(cls)), "kept": int(len(keep))})
        print(f"frame {fr['index']}: {dt:.2f} s, {len(keep)} kept of {len(cls)}", flush=True)
    secs = [r["seconds"] for r in rows]
    report = {
        "manifest": str(args.manifest), "manifest_sha256": sha256(Path(args.manifest)),
        "frames_used": str(args.frames_used), "config": str(args.config), "weights": str(args.weights),
        "weights_sha256": sha256(Path(args.weights)), "score_thresh": SCORE_THRESH, "classes": COCO_CLASSES,
        "scale": args.scale, "min_size_test": cfg.INPUT.MIN_SIZE_TEST, "max_size_test": cfg.INPUT.MAX_SIZE_TEST,
        "every": args.every, "frames_selected": [fr["index"] for fr in frames], "resumed": bool(args.resume),
        "versions": versions(), "frames": rows, "frames_n": len(rows), "wall_s": time.monotonic() - t_all,
        "seconds_per_frame_mean": float(np.mean(secs)) if secs else None,
        "seconds_per_frame_median": float(np.median(secs)) if secs else None,
        "loadavg_1m": os.getloadavg()[0],
    }
    (out / "detect.json").write_text(json.dumps(report, indent=1))
    print(json.dumps({k: report[k] for k in ("frames_n", "wall_s", "seconds_per_frame_mean", "seconds_per_frame_median", "loadavg_1m")}))
    return 0


def main(argv=None) -> int:
    argv = sys.argv[1:] if argv is None else argv
    if argv == ["--versions"]:
        print(json.dumps(versions()))
        return 0
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    d = sub.add_parser("detect")
    d.add_argument("--manifest", required=True)
    d.add_argument("--frames-used", required=True)
    d.add_argument("--config", required=True)
    d.add_argument("--weights", required=True)
    d.add_argument("--out", required=True)
    d.add_argument("--limit", type=int, default=0)
    d.add_argument("--threads", type=int, default=2)
    d.add_argument("--scale", choices=("native", "800"), required=True,
                   help="native: MIN_SIZE_TEST = the frames' height (Amendment 3, primary); 800: the config's test scale")
    d.add_argument("--every", type=int, default=1, help="every Nth frame of frames_used, from the first (the scale check: 3)")
    d.add_argument("--resume", action="store_true", help="skip frames whose masks exist")
    a = ap.parse_args(argv)
    return cmd_detect(a)


if __name__ == "__main__":
    sys.exit(main())
