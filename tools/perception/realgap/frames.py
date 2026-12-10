"""Frame sets for the sim-to-real diagnosis: one reader for real and simulated frames.

- A prepared real set (perception/real_urfall.py prepare, or split.py subset):
  frames.u8 (N x 180 x 320 grey) and index.jsonl ({"sequence", "frame", "label"}).
- A rendered split (vigil_perception_data): images.u8, seg.u8, posture.u8,
  instance.u8 (N x 180 x 320 each) and meta.jsonl.

The network input is the product's (vigil-perception model.rs `input_tensor`):
the 8-bit frame scaled to 0-1 with PAD_TOP black rows above and below.
"""

import json
import os

os.environ.setdefault("OMP_NUM_THREADS", "2")

from pathlib import Path

import numpy as np

W, H = 320, 180
PAD_TOP = 6
INPUT_H = H + 2 * PAD_TOP
STRIDE = 4
GRID_W, GRID_H = W // STRIDE, INPUT_H // STRIDE
# PerceivedPosture::ALL, the model's posture channel order (vigil-contract perception.rs).
POSTURES = ["LyingInBed", "SittingInBed", "SittingOnBedEdge", "Standing", "Walking", "SittingInChair", "LyingOnFloor", "SittingOnFloor"]
FLOOR = (POSTURES.index("LyingOnFloor"), POSTURES.index("SittingOnFloor"))
SEG_V2 = ["floor", "bed", "furniture", "person", "walker", "robot", "wall", "chair"]
SEG_PERSON = 3


def box_mask(boxes: list) -> np.ndarray:
    """Camera-pixel mask of the union of [x0, y0, x1, y1] boxes (pixels, x right, y down), each cut at the frame's
    edges: every pixel a box touches."""
    m = np.zeros((H, W), bool)
    for x0, y0, x1, y1 in boxes:
        m[max(0, int(np.floor(y0))) : min(H, int(np.ceil(y1))), max(0, int(np.floor(x0))) : min(W, int(np.ceil(x1)))] = True
    return m


class RealSet:
    def __init__(self, root: Path):
        root = Path(root)
        self.root = root
        self.rows = [json.loads(l) for l in (root / "index.jsonl").read_text().splitlines() if l.strip()]
        n = len(self.rows)
        size = (root / "frames.u8").stat().st_size
        if size != n * W * H:
            raise SystemExit(f"{root}: {size} bytes of frames for {n} rows")
        self.images = np.memmap(root / "frames.u8", np.uint8, "r", shape=(n, H, W))

    def __len__(self) -> int:
        return len(self.rows)

    def sequences(self) -> dict[str, list[int]]:
        """Frame indices per sequence, in file order."""
        out: dict[str, list[int]] = {}
        for i, r in enumerate(self.rows):
            out.setdefault(r["sequence"], []).append(i)
        return out

    def steps(self, step: int = 6) -> list[int]:
        """Every `step`-th frame of each sequence from its first: the 5 Hz perceiver steps
        (vigil_perception_eval `rows.iter().step_by(6)`)."""
        return [i for idx in self.sequences().values() for i in idx[::step]]


class SimSplit:
    def __init__(self, root: Path):
        root = Path(root)
        self.root = root
        self.meta = [json.loads(l) for l in (root / "meta.jsonl").read_text().splitlines() if l.strip()]
        n = len(self.meta)
        self.images = np.memmap(root / "images.u8", np.uint8, "r", shape=(n, H, W))
        self.seg = np.memmap(root / "seg.u8", np.uint8, "r", shape=(n, H, W))
        self.posture = np.memmap(root / "posture.u8", np.uint8, "r", shape=(n, H, W))
        self.instance = np.memmap(root / "instance.u8", np.uint8, "r", shape=(n, H, W))

    def __len__(self) -> int:
        return len(self.meta)


def open_set(root: Path):
    root = Path(root)
    if (root / "index.jsonl").exists():
        return RealSet(root)
    if (root / "meta.jsonl").exists():
        return SimSplit(root)
    raise SystemExit(f"{root}: neither a prepared real set nor a rendered split")


def load_infer(path: Path) -> dict:
    """An infer.py file with every array read once (an npz decompresses on each access)."""
    with np.load(path) as z:
        return {k: z[k] for k in z.files}


def input_tensor(img: np.ndarray) -> np.ndarray:
    """1 x 1 x INPUT_H x W float32, as vigil-perception model.rs builds it."""
    x = np.zeros((1, 1, INPUT_H, W), np.float32)
    x[0, 0, PAD_TOP : PAD_TOP + H] = img.astype(np.float32) / 255.0
    return x


def to_grid(mask: np.ndarray) -> np.ndarray:
    """A camera-pixel boolean mask -> the share of each stride-4 output cell it covers (GRID_H x GRID_W)."""
    pad = np.zeros((INPUT_H, W), np.float32)
    pad[PAD_TOP : PAD_TOP + H] = mask
    return pad.reshape(GRID_H, STRIDE, GRID_W, STRIDE).mean(axis=(1, 3))
