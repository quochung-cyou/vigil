"""Reads a split written by vigil_perception_data (see code/crates/
vigil-perception-lab/src/dataset.rs) and builds the training targets on the
stride-4 grid: segmentation by majority vote per cell, posture by majority
over the cell's person pixels (255 = none), and keypoint heatmaps as
Gaussians (sigma 1.5 cells) at each labelled joint.

v2 (`Split(..., v2=True)`) also returns the depth target on the stride-2
grid (median range of the cell's pixels that see a surface, metres; 0 where
fewer than two do) and, when augmenting, applies the domain randomisation of
`randomise` [D], chosen before training and never tuned on real data:
- surface texture: background, bed and furniture pixels each get their own
  procedural pattern (gratings and blocky noise) multiplying the image, as
  patterned floors, wallpaper and bedding would at 850 nm;
- flat clutter: soft ellipses printed on background pixels (rugs, towels,
  clothes on the floor), labelled background, depth unchanged;
- optics and processing: Gaussian blur, gamma;
- the camera-to-camera gain, offset and noise of v1;
- horizontal mirror (the fisheye model is symmetric about the vertical
  image axis), swapping the left and right joints.

M3's three training flags (docs/results/perception_realvideo_preregistration.md
RV-B, RV-C, RV-D and RV.1.4), each "rv1" or "off", off by default:
- `people`: each person's reflectance and clothes texture, per person from
  the split's instance labels (instance.u8, read only with people rv1);
- `soft`: a wider blur in place of today's, then a down-and-up resample;
- `tone`: a random monotone grey-level curve, an exposure gain, clipping.
They act on v2's training augmentation only, in RV.1.4's order. Each step
draws from the loader's generator only when its flag is on, so with every
flag off each draw and each sample is today's, bit for bit (`check_rv`)."""

import functools
import json
import warnings
from pathlib import Path

import numpy as np
import torch
from torch.utils.data import Dataset

from vigil_net import CAMERA_H, CAMERA_W, DEPTH_H, DEPTH_STRIDE, DEPTH_W, GRID_H, GRID_W, INPUT_H, INPUT_W, KEYPOINTS, PAD_TOP, STRIDE

N_SEG = 6
NO_POSTURE = 255
NO_INSTANCE = 255  # instance.u8 off person pixels (vigil-perception-lab labels.rs NO_INSTANCE)
MAX_PEOPLE = 3
SIGMA_CELLS = 1.5

# M3's flags (the pre-registration's RV-B, RV-C and RV-D). Each value below is
# the registration's. The five marked C2 are the endpoints Amendment C2 may
# move once, inside the outer limits in RV_C2_LIMITS: one line each.
RV_FLAGS = ("off", "rv1")
# RV-B, people's appearance.
PEOPLE_SHARE = 0.5  # [D] half the frames; the other half keep the renders' own people
PEOPLE_R_LO = 0.7  # C2. [D] +-30 %, about the rendered people's grey over the rest, 1.01-1.79 around 1.33 (RV.0.3)
PEOPLE_R_HI = 1.3  # C2. As PEOPLE_R_LO.
PEOPLE_C_LO = 0.2  # [D, final] plain clothes
PEOPLE_C_HI = 1.0  # C2. Spans the probes (0.5, 1.0) and UR Fall's visible-light texture (0.50 against 0.19, RV.0.3)
# RV-C, the grey-level curve.
TONE_SHARE = 0.5  # [D] half the frames
TONE_KNOTS = (0.0, 64.0, 128.0, 192.0, 255.0)  # the curve's knots, grey levels (RV-C)
TONE_DIRICHLET = (4.0, 4.0, 4.0, 4.0)  # [D, final] the knots' images: its mean is about the identity
TONE_G_LO = 0.6  # C2. [D] UR Fall's mean grey over the renders', 81 / 128 = 0.63 (RV.0.3)
TONE_G_HI = 1.2  # C2. [D] the renders already saturate 10.5 % of their pixels (RV.0.3): brighter is kept short
# RV-D, softness.
SOFT_BLUR_SHARE = 0.5  # [D, final] today's blur is 30 %
SOFT_SIGMA = (0.5, 2.0)  # [D, final] px; past the probe's sigma 1.5, which cost F1 0.03 (RV.0.4); today's 0.5-1.2
SOFT_RESAMPLE_SHARE = 0.25  # [D, final]
SOFT_FACTOR = (1.5, 2.5)  # [D, final] the Laplacian variance gap, 16 against 439 (RV.0.3)
# C2's outer limits for its five endpoints (RV-B and RV-C, each [D] there):
# each keeps today's look (1, or untextured) inside the range.
RV_C2_LIMITS = {"PEOPLE_R_LO": (0.5, 0.9), "PEOPLE_R_HI": (1.1, 1.5), "PEOPLE_C_HI": (0.5, 1.5), "TONE_G_LO": (0.4, 0.8), "TONE_G_HI": (1.0, 1.4)}


def pad(img: np.ndarray, fill: int) -> np.ndarray:
    out = np.full((INPUT_H, INPUT_W), fill, dtype=img.dtype)
    out[PAD_TOP : PAD_TOP + CAMERA_H] = img
    return out


def cell_counts(lab: np.ndarray, gh: int, gw: int, s: int, n: int) -> np.ndarray:
    """Per-cell label counts (gh x gw x n) of an s x s blocked label image, in one bincount."""
    cells = lab.reshape(gh, s, gw, s).transpose(0, 2, 1, 3).reshape(gh * gw, s * s).astype(np.int64)
    idx = np.arange(gh * gw, dtype=np.int64)[:, None] * n + np.minimum(cells, n - 1)
    return np.bincount(idx.ravel(), minlength=gh * gw * n).reshape(gh, gw, n)


def cell_majority(lab: np.ndarray, n: int, ignore: int | None = None) -> np.ndarray:
    """Most frequent label in each STRIDE x STRIDE cell (ignoring `ignore`); ties to the lower label."""
    counts = cell_counts(lab, GRID_H, GRID_W, STRIDE, n)
    best = counts.argmax(-1).astype(np.uint8)
    if ignore is not None:
        best[counts.max(-1) == 0] = ignore
    return best


def cell_target(lab: np.ndarray, n: int, walker: int | None = None, walker_px: int = 0, keep: tuple[int, ...] = ()) -> np.ndarray:
    """The segmentation target per STRIDE x STRIDE cell. With walker_px 0 (M1's
    rule, the default) it is cell_majority. With walker_px k > 0 (M2, docs/results/
    perception_m2_preregistration.md W.1.1) a cell is `walker` where the walker
    holds at least k of its pixels and the cell's majority is none of `keep`
    (person and robot), else its majority: the walker's thin tubes keep their
    cells, connected, where the majority leaves them to the floor."""
    if walker_px <= 0:
        return cell_majority(lab, n)
    counts = cell_counts(lab, GRID_H, GRID_W, STRIDE, n)
    best = counts.argmax(-1).astype(np.uint8)
    thick = (counts[..., walker] >= walker_px) & ~np.isin(best, keep)
    best[thick] = walker
    return best


def walker_target_classes(classes: list[str]) -> tuple[int, tuple[int, ...]]:
    """The walker's class index and the classes it never takes a cell from."""
    return classes.index("walker"), tuple(classes.index(c) for c in ("person", "robot"))


def heatmaps(kps: np.ndarray) -> np.ndarray:
    """kps: MAX_PEOPLE x 14 x [u, v, vis] in camera pixels -> 14 x GRID_H x GRID_W in [0, 1]."""
    ys, xs = np.mgrid[0:GRID_H, 0:GRID_W].astype(np.float32) + 0.5
    out = np.zeros((len(KEYPOINTS), GRID_H, GRID_W), np.float32)
    for person in kps:
        for j, (u, v, vis) in enumerate(person):
            if vis < 1:
                continue
            cx, cy = u / STRIDE, (v + PAD_TOP) / STRIDE
            g = np.exp(-((xs - cx) ** 2 + (ys - cy) ** 2) / (2 * SIGMA_CELLS**2))
            out[j] = np.maximum(out[j], g)
    return out


def depth_cells(depth_mm: np.ndarray) -> np.ndarray:
    """Padded camera depth (mm, 0 = no surface) -> stride-2 target, metres:
    the median of a cell's valid pixels, 0 where fewer than two are valid."""
    s = DEPTH_STRIDE
    blocks = depth_mm.reshape(DEPTH_H, s, DEPTH_W, s).transpose(0, 2, 1, 3).reshape(DEPTH_H, DEPTH_W, s * s)
    valid = (blocks > 0).sum(-1)
    # Median of the valid values: sort with "no surface" last, then take the
    # middle one (odd count) or the mean of the middle two (even count).
    v = np.sort(np.where(blocks > 0, blocks, np.iinfo(np.uint16).max).astype(np.float32), axis=-1)
    lo = np.take_along_axis(v, np.clip((valid - 1) // 2, 0, s * s - 1)[..., None], -1)[..., 0]
    hi = np.take_along_axis(v, np.clip(valid // 2, 0, s * s - 1)[..., None], -1)[..., 0]
    med = (lo + hi) / 2.0
    return np.where(valid >= 2, med / 1000.0, 0.0).astype(np.float32)


def seg_cells2(seg: np.ndarray, n_seg: int = N_SEG) -> np.ndarray:
    """Padded per-pixel segmentation -> stride-2 majority class (for depth metrics by class)."""
    return cell_counts(seg, DEPTH_H, DEPTH_W, DEPTH_STRIDE, n_seg).argmax(-1).astype(np.uint8)


def dataset_classes(root: str | Path) -> list[str]:
    """Segmentation classes of a dataset (dataset.json); v1's without one."""
    p = Path(root) / "dataset.json"
    if p.exists():
        return json.loads(p.read_text())["segClasses"]
    from vigil_net import SEG_CLASSES

    return list(SEG_CLASSES)


# Joint index pairs that trade places in a mirrored image (left/right of the person).
MIRROR_PAIRS = [(2, 3), (4, 5), (6, 7), (8, 9), (10, 11), (12, 13)]


def blur(x: np.ndarray, sigma: float) -> np.ndarray:
    """Separable Gaussian blur (reflect-padded), sigma in pixels."""
    r = max(1, int(np.ceil(3 * sigma)))
    k = np.exp(-0.5 * (np.arange(-r, r + 1) / sigma) ** 2)
    k /= k.sum()
    p = np.pad(x, ((r, r), (r, r)), mode="reflect")
    rows = np.apply_along_axis(lambda v: np.convolve(v, k, mode="valid"), 1, p)
    return np.apply_along_axis(lambda v: np.convolve(v, k, mode="valid"), 0, rows)


_GRIDS: dict[tuple[int, int], tuple[np.ndarray, np.ndarray]] = {}


def _grid(h: int, w: int) -> tuple[np.ndarray, np.ndarray]:
    """Pixel row and column coordinates (float32), built once per image size."""
    if (h, w) not in _GRIDS:
        ys, xs = np.mgrid[0:h, 0:w].astype(np.float32)
        _GRIDS[(h, w)] = (ys, xs)
    return _GRIDS[(h, w)]


def texture(rng: np.random.Generator, h: int, w: int) -> np.ndarray:
    """A procedural surface pattern in [-1, 1]: 1-3 gratings plus blocky noise [D]."""
    ys, xs = _grid(h, w)
    t = np.zeros((h, w), np.float32)
    for _ in range(rng.integers(1, 4)):
        f = rng.uniform(0.02, 0.25)
        a = rng.uniform(0, np.pi)
        k = np.float32(2 * np.pi * f)
        t += np.cos(xs * (k * np.float32(np.cos(a))) + ys * (k * np.float32(np.sin(a))) + np.float32(rng.uniform(0, 2 * np.pi)))
    cell = int(rng.integers(4, 24))
    gh, gw = -(-h // cell), -(-w // cell)
    blocks = rng.uniform(-1, 1, (gh, gw)).astype(np.float32)
    t += 1.5 * np.kron(blocks, np.ones((cell, cell), np.float32))[:h, :w]
    return t / max(float(np.abs(t).max()), 1e-6)


def bilinear(x: np.ndarray, oh: int, ow: int) -> np.ndarray:
    """Bilinear resize to oh x ow: pixel centres aligned, edges clamped, no
    antialias filter (torch's interpolate with align_corners False, OpenCV's
    INTER_LINEAR; check_rv compares it with torch's)."""

    def axis(n_in: int, n_out: int):
        s = np.clip((np.arange(n_out) + 0.5) * (n_in / n_out) - 0.5, 0, n_in - 1)
        i0 = np.floor(s).astype(np.int64)
        return i0, np.minimum(i0 + 1, n_in - 1), s - i0

    y0, y1, ty = axis(x.shape[0], oh)
    x0, x1, tx = axis(x.shape[1], ow)
    rows = x[y0] * (1 - ty)[:, None] + x[y1] * ty[:, None]
    return rows[:, x0] * (1 - tx) + rows[:, x1] * tx


def resample(x: np.ndarray, factor: float) -> np.ndarray:
    """Down by `factor` and back up to the image's size, bilinear both ways (RV-D)."""
    h, w = x.shape
    return bilinear(bilinear(x, max(1, round(h / factor)), max(1, round(w / factor))), h, w)


def people_rv1(rng: np.random.Generator, x: np.ndarray, inst: np.ndarray) -> np.ndarray:
    """RV-B: in PEOPLE_SHARE of the frames each person, by its index in `inst`,
    gets its own reflectance scale r ~ U[PEOPLE_R_LO, PEOPLE_R_HI] and its own
    texture, pixels x (1 + c x pattern) with c ~ U[PEOPLE_C_LO, PEOPLE_C_HI]
    and pattern `texture`. Other pixels are untouched. No clip here, as in
    probes.py's texture:C, the probe C2 maps c_hi by: the photometric step clips."""
    if rng.random() < PEOPLE_SHARE:
        h, w = x.shape
        for k in np.unique(inst[inst != NO_INSTANCE]):
            r = rng.uniform(PEOPLE_R_LO, PEOPLE_R_HI)
            c = rng.uniform(PEOPLE_C_LO, PEOPLE_C_HI)
            x = np.where(inst == k, x * (r * (1 + c * texture(rng, h, w))), x)
    return x


def soft_rv1(rng: np.random.Generator, x: np.ndarray) -> np.ndarray:
    """RV-D: the blur in SOFT_BLUR_SHARE of the frames, sigma ~ U[SOFT_SIGMA]
    (in place of today's 30 %, 0.5-1.2), then in SOFT_RESAMPLE_SHARE of them
    the down-and-up resample by U[SOFT_FACTOR]."""
    if rng.random() < SOFT_BLUR_SHARE:
        x = blur(x, rng.uniform(*SOFT_SIGMA))
    if rng.random() < SOFT_RESAMPLE_SHARE:
        x = resample(x, rng.uniform(*SOFT_FACTOR))
    return x


def tone_curve(dirichlet: np.ndarray) -> np.ndarray:
    """The curve's images at TONE_KNOTS: 255 x the cumulative sums of the draw, from 0
    (the last one is 255 exactly: the draw sums to 1)."""
    return 255.0 * np.concatenate([[0.0], np.cumsum(dirichlet)[:-1], [1.0]])


def tone_rv1(rng: np.random.Generator, x: np.ndarray) -> np.ndarray:
    """RV-C: in TONE_SHARE of the frames a random monotone curve, linear between
    TONE_KNOTS (grey outside 0-255 takes the end knots' images), then an exposure
    gain g ~ U[TONE_G_LO, TONE_G_HI] and clipping to 0-255."""
    if rng.random() < TONE_SHARE:
        images = tone_curve(rng.dirichlet(TONE_DIRICHLET))
        g = rng.uniform(TONE_G_LO, TONE_G_HI)
        x = np.clip(np.interp(x, TONE_KNOTS, images) * g, 0, 255)
    return x


def rv_flags(people: str, tone: str, soft: str) -> tuple[str, str, str]:
    for name, v in (("people", people), ("tone", tone), ("soft", soft)):
        if v not in RV_FLAGS:
            raise ValueError(f"{name} {v!r}: use one of {RV_FLAGS}")
    return people, tone, soft


def randomise(rng: np.random.Generator, img: np.ndarray, seg: np.ndarray, n_seg: int = N_SEG,
              inst: np.ndarray | None = None, people: str = "off", tone: str = "off", soft: str = "off") -> np.ndarray:
    """Domain randomisation of one 8-bit camera image (float out), see the module notes [D].
    Textured surfaces: background/floor, bed, furniture, and with v2 labels walls and chairs
    on their own; clutter lies on class 0 (v1 background, v2 floor).
    M3's flags in RV.1.4's order: people (needs `inst`, the frame's instance.u8) first,
    then today's surfaces and clutter, soft (in place of today's blur), tone, today's gamma."""
    rv_flags(people, tone, soft)
    x = img.astype(np.float32)
    h, w = x.shape
    if people == "rv1":
        if inst is None:
            raise ValueError("people rv1 needs the frame's instance labels")
        x = people_rv1(rng, x, inst)
    surfaces = (0, 1, 2, 6, 7) if n_seg == 8 else (0, 1, 2)
    for cls in surfaces:
        if rng.random() < 0.5:
            m = seg == cls
            if m.any():
                x = np.where(m, x * (1 + rng.uniform(0.05, 0.35) * texture(rng, h, w)), x)
    if rng.random() < 0.4:
        ys, xs = _grid(h, w)
        bg = seg == 0
        for _ in range(rng.integers(1, 5)):
            cy, cx = rng.uniform(0, h), rng.uniform(0, w)
            ay, ax = rng.uniform(3, 25), rng.uniform(3, 25)
            a = rng.uniform(0, np.pi)
            dx, dy = xs - cx, ys - cy
            u = (dx * np.cos(a) + dy * np.sin(a)) / ax
            v = (-dx * np.sin(a) + dy * np.cos(a)) / ay
            inside = 1 / (1 + np.exp(np.clip((np.sqrt(u * u + v * v) - 1) * 8, -30, 30)))
            k = rng.uniform(0.3, 1.8)
            x = np.where(bg, x * (1 + (k - 1) * inside), x)
    if soft == "rv1":
        x = soft_rv1(rng, x)
    elif rng.random() < 0.3:
        x = blur(x, rng.uniform(0.5, 1.2))
    if tone == "rv1":
        x = tone_rv1(rng, x)
    if rng.random() < 0.5:
        x = 255.0 * (np.clip(x, 0, 255) / 255.0) ** rng.uniform(0.7, 1.4)
    return x


class Split(Dataset):
    def __init__(self, root: str | Path, split: str, augment: bool = False, limit: int | None = None, v2: bool = False, walker_cell_px: int = 0,
                 people: str = "off", tone: str = "off", soft: str = "off"):
        d = Path(root) / split
        # M3's flags (module notes): v2's training augmentation only.
        self.people, self.tone, self.soft = rv_flags(people, tone, soft)
        if "rv1" in (people, tone, soft) and not (augment and v2):
            raise ValueError("people, tone and soft act on v2's training augmentation (augment and v2)")
        # The walker's cell target (cell_target): 0 is the majority rule.
        self.walker_cell_px = walker_cell_px
        self.walker_class, self.walker_keep = walker_target_classes(dataset_classes(root))
        self.meta = [json.loads(l) for l in (d / "meta.jsonl").read_text().splitlines()]
        n = len(self.meta) if limit is None else min(limit, len(self.meta))
        px = CAMERA_H * CAMERA_W
        self.images = np.memmap(d / "images.u8", np.uint8, "r", shape=(len(self.meta), CAMERA_H, CAMERA_W))
        self.seg = np.memmap(d / "seg.u8", np.uint8, "r", shape=(len(self.meta), CAMERA_H, CAMERA_W))
        self.posture = np.memmap(d / "posture.u8", np.uint8, "r", shape=(len(self.meta), CAMERA_H, CAMERA_W))
        self.kps = np.fromfile(d / "keypoints.f32", "<f4").reshape(len(self.meta), MAX_PEOPLE, len(KEYPOINTS), 3)
        assert self.images.size == len(self.meta) * px
        self.v2 = v2
        self.n_seg = len(dataset_classes(root))
        if v2:
            self.depth = np.memmap(d / "depth.u16", "<u2", "r", shape=(len(self.meta), CAMERA_H, CAMERA_W))
        if self.people == "rv1":
            # Each person of RV-B; today's loader (people off) does not read instance.u8.
            self.instance = np.memmap(d / "instance.u8", np.uint8, "r", shape=(len(self.meta), CAMERA_H, CAMERA_W))
        self.n = n
        self.augment = augment
        self.rng = np.random.default_rng(0)

    def __len__(self) -> int:
        return self.n

    def photometric(self, x: np.ndarray) -> np.ndarray:
        """Camera-to-camera variation on the 8-bit output: gain, offset, extra noise [D]."""
        r = self.rng
        x = x.astype(np.float32)
        x = x * r.uniform(0.75, 1.25) + r.uniform(-8, 8)
        x = x + r.normal(0, r.uniform(0, 4), x.shape)
        return np.clip(x, 0, 255)

    def __getitem__(self, i: int):
        img = np.asarray(self.images[i])
        seg_px = np.asarray(self.seg[i])
        post_px = np.asarray(self.posture[i])
        kps = self.kps[i].copy()
        depth_px = np.asarray(self.depth[i]) if self.v2 else None
        if self.augment and self.v2:
            inst = np.asarray(self.instance[i]) if self.people == "rv1" else None
            img = randomise(self.rng, img, seg_px, self.n_seg, inst, self.people, self.tone, self.soft)
            if self.rng.random() < 0.5:
                img, seg_px, post_px, depth_px = (a[:, ::-1] for a in (img, seg_px, post_px, depth_px))
                seen = kps[..., 2] >= 1
                kps[..., 0] = np.where(seen, CAMERA_W - kps[..., 0], kps[..., 0])
                for a, b in MIRROR_PAIRS:
                    kps[:, [a, b]] = kps[:, [b, a]]
        x = self.photometric(img) if self.augment else img.astype(np.float32)
        x = pad(x, 0) / 255.0
        seg_pad = pad(np.ascontiguousarray(seg_px), 0)
        seg = cell_target(seg_pad, self.n_seg, self.walker_class, self.walker_cell_px, self.walker_keep)
        post = pad(np.ascontiguousarray(post_px), NO_POSTURE)
        post_cells = cell_majority(np.where(post == NO_POSTURE, 8, post), 9)
        post_cells[post_cells == 8] = NO_POSTURE
        heat = heatmaps(kps)
        out = (
            torch.from_numpy(np.ascontiguousarray(x[None]).astype(np.float32)),
            torch.from_numpy(seg.astype(np.int64)),
            torch.from_numpy(post_cells.astype(np.int64)),
            torch.from_numpy(heat),
            torch.from_numpy(kps),
        )
        if not self.v2:
            return out
        depth = depth_cells(pad(np.ascontiguousarray(depth_px), 0))
        return out + (torch.from_numpy(depth), torch.from_numpy(seg_cells2(seg_pad, self.n_seg).astype(np.int64)))


def _reference_majority(lab: np.ndarray, gh: int, gw: int, s: int, n: int) -> np.ndarray:
    """Plain per-class counts and argmax (ties to the lower label)."""
    cells = lab.reshape(gh, s, gw, s).transpose(0, 2, 1, 3).reshape(gh, gw, -1)
    return np.stack([(cells == k).sum(-1) for k in range(n)], -1).argmax(-1)


def _reference_depth(depth_mm: np.ndarray) -> np.ndarray:
    s = DEPTH_STRIDE
    blocks = depth_mm.reshape(DEPTH_H, s, DEPTH_W, s).transpose(0, 2, 1, 3).reshape(DEPTH_H, DEPTH_W, s * s)
    vals = np.where(blocks > 0, blocks.astype(np.float64), np.nan)
    valid = (blocks > 0).sum(-1)
    with warnings.catch_warnings():
        warnings.simplefilter("ignore", RuntimeWarning)
        med = np.nanmedian(vals, axis=-1)
    return np.where(valid >= 2, med / 1000.0, 0.0)


def check_target() -> None:
    """The walker's cell target on synthetic labels (no dataset): M1's rule at
    walker_px 0; at 4, a one-pixel tube along a cell row keeps its cells over
    the floor and leaves them to a person or robot under it."""
    walker, keep, n = 4, (3, 5), 8
    lab = np.zeros((INPUT_H, INPUT_W), np.uint8)
    lab[8, 80:120] = walker  # 4 px in each of the cells (2, 20..29)
    assert (cell_target(lab, n, walker, 0, keep) == cell_majority(lab, n)).all()
    assert not (cell_majority(lab, n) == walker).any()
    t = cell_target(lab, n, walker, 4, keep)
    assert (t[2, 20:30] == walker).all() and (t == walker).sum() == 10, np.argwhere(t == walker)
    lab[9:12, 80:100] = 3  # a person under the tube's first five cells
    t = cell_target(lab, n, walker, 4, keep)
    assert (t[2, 20:25] == 3).all() and (t[2, 25:30] == walker).all() and (t == walker).sum() == 5
    lab[9:12, 100:120] = 1  # the bed under the rest: the walker keeps those cells
    t = cell_target(lab, n, walker, 4, keep)
    assert (t[2, 25:30] == walker).all()
    # Three walker pixels are not enough at 4.
    lab = np.zeros((INPUT_H, INPUT_W), np.uint8)
    lab[8, 80:83] = walker
    assert not (cell_target(lab, n, walker, 4, keep) == walker).any()
    print("check-target: OK (M1's rule at 0; at 4 the tube keeps its cells over floor and bed, not over a person)")


def check(root: str, n: int = 40) -> None:
    """Self-test on a v2 dataset: the fast targets equal the reference ones; per-sample time."""
    import time

    check_target()
    s = Split(root, "val", v2=True)
    for i in np.linspace(0, len(s) - 1, n).astype(int):
        seg = pad(np.asarray(s.seg[i]), 0)
        assert (cell_majority(seg, s.n_seg) == _reference_majority(seg, GRID_H, GRID_W, STRIDE, s.n_seg)).all()
        assert (seg_cells2(seg, s.n_seg) == _reference_majority(seg, DEPTH_H, DEPTH_W, DEPTH_STRIDE, s.n_seg)).all()
        d = pad(np.asarray(s.depth[i]), 0)
        assert np.allclose(depth_cells(d), _reference_depth(d), atol=1e-6), f"depth cells differ at {i}"
    t = Split(root, "train", augment=True, v2=True)
    t0 = time.time()
    for i in range(n):
        t[i]
    print(f"check: OK ({n} frames: targets equal the references; {1000 * (time.time() - t0) / n:.1f} ms per augmented sample)")


# ---- check_rv: M3's flags on a synthetic split (no dataset needed) ----


def write_synthetic_split(root: str | Path, frames: int = 9, val: int = 3, seed: int = 0, instance: bool = True) -> Path:
    """A small v2 dataset in the layout Split reads: dataset.json, and train and val
    each with images.u8, seg.u8, posture.u8, instance.u8 (unless `instance` is
    False), depth.u16, keypoints.f32 and meta.jsonl. Grey ramps with noise; v2's
    eight classes in fixed boxes; frame k holds two, one or no people (k mod 3),
    each in its own box with its own instance index. Refuses an existing root."""
    from vigil_net import SEG_CLASSES_V2

    root = Path(root)
    root.mkdir(parents=True, exist_ok=False)
    cls = {c: i for i, c in enumerate(SEG_CLASSES_V2)}
    (root / "dataset.json").write_text(json.dumps({"segClasses": list(SEG_CLASSES_V2), "synthetic": "dataset.write_synthetic_split"}) + "\n")
    ys, xs = np.mgrid[0:CAMERA_H, 0:CAMERA_W]
    boxes = [("wall", 0, 40, 0, CAMERA_W), ("furniture", 40, 80, 0, 40), ("bed", 100, 150, 250, 315),
             ("chair", 120, 160, 100, 130), ("walker", 90, 110, 150, 170), ("robot", 160, 175, 10, 40)]
    for si, (split, n) in enumerate((("train", frames), ("val", val))):
        d = root / split
        d.mkdir()
        files = {f: open(d / f, "wb") for f in ("images.u8", "seg.u8", "posture.u8", "depth.u16", "keypoints.f32") + (("instance.u8",) if instance else ())}
        meta = []
        for k in range(n):
            rng = np.random.default_rng([seed, si, k])
            grey = 40 + 120 * xs / CAMERA_W + 40 * ys / CAMERA_H + rng.normal(0, 12, (CAMERA_H, CAMERA_W))
            seg = np.full((CAMERA_H, CAMERA_W), cls["floor"], np.uint8)
            for c, y0, y1, x0, x1 in boxes:
                seg[y0:y1, x0:x1] = cls[c]
            post = np.full_like(seg, NO_POSTURE)
            inst = np.full_like(seg, NO_INSTANCE)
            kps = np.zeros((MAX_PEOPLE, len(KEYPOINTS), 3), np.float32)
            people = []
            for p, (y0, y1, x0, x1) in enumerate([(50, 120, 60, 95), (60, 150, 180, 215)][: 2 - k % 3]):
                dy, dx = (int(v) for v in rng.integers(-8, 9, 2))
                box = (slice(y0 + dy, y1 + dy), slice(x0 + dx, x1 + dx))
                seg[box], post[box], inst[box] = cls["person"], int(rng.integers(0, 8)), p
                grey[box] *= 1.3
                kps[p, :, 0] = rng.uniform(x0 + dx, x1 + dx, len(KEYPOINTS))
                kps[p, :, 1] = rng.uniform(y0 + dy, y1 + dy, len(KEYPOINTS))
                kps[p, :, 2] = 2
                people.append({"id": f"p{p}", "role": "Resident", "posture": "Standing", "state": "synthetic", "position": [0.0, 0.0]})
            depth = rng.integers(500, 6000, (CAMERA_H, CAMERA_W)).astype("<u2")
            depth[rng.random((CAMERA_H, CAMERA_W)) < 0.05] = 0
            files["images.u8"].write(np.clip(np.rint(grey), 0, 255).astype(np.uint8).tobytes())
            files["seg.u8"].write(seg.tobytes())
            files["posture.u8"].write(post.tobytes())
            files["depth.u16"].write(depth.tobytes())
            files["keypoints.f32"].write(kps.astype("<f4").tobytes())
            if instance:
                files["instance.u8"].write(inst.tobytes())
            meta.append(json.dumps({"i": k, "layout": "synthetic", "people": people}))
        for f in files.values():
            f.close()
        (d / "meta.jsonl").write_text("\n".join(meta) + "\n")
    return root


class _Draws:
    """A generator that records every draw (method, arguments) and passes it through.
    With `coin`, every coin (random() without arguments) is that value instead."""

    def __init__(self, seed: int, coin: float | None = None):
        self.g = np.random.default_rng(seed)
        self.coin = coin
        self.calls: list = []

    def __getattr__(self, name: str):
        f = getattr(self.g, name)

        def draw(*args, **kw):
            self.calls.append((name, args, tuple(sorted(kw.items()))))
            if name == "random" and not args and not kw and self.coin is not None:
                return self.coin
            return f(*args, **kw)

        return draw


# Forced coins just either side of every share the augmentation draws against
# (today's 0.5, 0.4 and 0.3; RV's 0.5 and 0.25) and at both ends: each branch
# is taken and left on both sides of its share, so a moved share shows, which
# random coins (a 1 % move is hit by 1 % of them) would rarely show.
_COINS = tuple(sorted({0.0, 1 - 1e-9} | {t + e for t in (0.25, 0.3, 0.4, 0.5) for e in (-1e-9, 1e-9)}))


# Today's augmentation (main at a20cbbc7, before M3's flags), kept verbatim and cut
# at its steps: with every flag off the loader must give these samples bit for bit.


def _reference_texture(rng, h: int, w: int) -> np.ndarray:
    ys, xs = _grid(h, w)
    t = np.zeros((h, w), np.float32)
    for _ in range(rng.integers(1, 4)):
        f = rng.uniform(0.02, 0.25)
        a = rng.uniform(0, np.pi)
        k = np.float32(2 * np.pi * f)
        t += np.cos(xs * (k * np.float32(np.cos(a))) + ys * (k * np.float32(np.sin(a))) + np.float32(rng.uniform(0, 2 * np.pi)))
    cell = int(rng.integers(4, 24))
    gh, gw = -(-h // cell), -(-w // cell)
    blocks = rng.uniform(-1, 1, (gh, gw)).astype(np.float32)
    t += 1.5 * np.kron(blocks, np.ones((cell, cell), np.float32))[:h, :w]
    return t / max(float(np.abs(t).max()), 1e-6)


def _reference_blur_px(x: np.ndarray, sigma: float) -> np.ndarray:
    r = max(1, int(np.ceil(3 * sigma)))
    k = np.exp(-0.5 * (np.arange(-r, r + 1) / sigma) ** 2)
    k /= k.sum()
    p = np.pad(x, ((r, r), (r, r)), mode="reflect")
    rows = np.apply_along_axis(lambda v: np.convolve(v, k, mode="valid"), 1, p)
    return np.apply_along_axis(lambda v: np.convolve(v, k, mode="valid"), 0, rows)


def _reference_surfaces(rng, x: np.ndarray, seg: np.ndarray, n_seg: int) -> np.ndarray:
    """randomise's surface textures and clutter (RV.1.4 step 2)."""
    h, w = x.shape
    surfaces = (0, 1, 2, 6, 7) if n_seg == 8 else (0, 1, 2)
    for cls in surfaces:
        if rng.random() < 0.5:
            m = seg == cls
            if m.any():
                x = np.where(m, x * (1 + rng.uniform(0.05, 0.35) * _reference_texture(rng, h, w)), x)
    if rng.random() < 0.4:
        ys, xs = _grid(h, w)
        bg = seg == 0
        for _ in range(rng.integers(1, 5)):
            cy, cx = rng.uniform(0, h), rng.uniform(0, w)
            ay, ax = rng.uniform(3, 25), rng.uniform(3, 25)
            a = rng.uniform(0, np.pi)
            dx, dy = xs - cx, ys - cy
            u = (dx * np.cos(a) + dy * np.sin(a)) / ax
            v = (-dx * np.sin(a) + dy * np.cos(a)) / ay
            inside = 1 / (1 + np.exp(np.clip((np.sqrt(u * u + v * v) - 1) * 8, -30, 30)))
            k = rng.uniform(0.3, 1.8)
            x = np.where(bg, x * (1 + (k - 1) * inside), x)
    return x


def _reference_blur(rng, x: np.ndarray) -> np.ndarray:
    """randomise's blur, the step soft rv1 replaces."""
    if rng.random() < 0.3:
        x = _reference_blur_px(x, rng.uniform(0.5, 1.2))
    return x


def _reference_gamma(rng, x: np.ndarray) -> np.ndarray:
    if rng.random() < 0.5:
        x = 255.0 * (np.clip(x, 0, 255) / 255.0) ** rng.uniform(0.7, 1.4)
    return x


def _reference_photometric(rng, x: np.ndarray) -> np.ndarray:
    x = x.astype(np.float32)
    x = x * rng.uniform(0.75, 1.25) + rng.uniform(-8, 8)
    x = x + rng.normal(0, rng.uniform(0, 4), x.shape)
    return np.clip(x, 0, 255)


def _reference_sample(s: Split, i: int, rng, rv: tuple[str, str, str] = ("off", "off", "off")):
    """Today's Split.__getitem__ on s's frame i, drawing from rng. With `rv`
    (people, tone, soft) the live RV steps go in at RV.1.4's places: people
    first, soft in place of today's blur, tone before today's gamma."""
    people, tone, soft = rv
    img = np.asarray(s.images[i])
    seg_px = np.asarray(s.seg[i])
    post_px = np.asarray(s.posture[i])
    kps = s.kps[i].copy()
    depth_px = np.asarray(s.depth[i]) if s.v2 else None
    if s.augment and s.v2:
        x = img.astype(np.float32)
        if people == "rv1":
            x = people_rv1(rng, x, np.asarray(s.instance[i]))
        x = _reference_surfaces(rng, x, seg_px, s.n_seg)
        x = soft_rv1(rng, x) if soft == "rv1" else _reference_blur(rng, x)
        if tone == "rv1":
            x = tone_rv1(rng, x)
        img = _reference_gamma(rng, x)
        if rng.random() < 0.5:
            img, seg_px, post_px, depth_px = (a[:, ::-1] for a in (img, seg_px, post_px, depth_px))
            seen = kps[..., 2] >= 1
            kps[..., 0] = np.where(seen, CAMERA_W - kps[..., 0], kps[..., 0])
            for a, b in MIRROR_PAIRS:
                kps[:, [a, b]] = kps[:, [b, a]]
    x = _reference_photometric(rng, img) if s.augment else img.astype(np.float32)
    x = pad(x, 0) / 255.0
    seg_pad = pad(np.ascontiguousarray(seg_px), 0)
    seg = cell_target(seg_pad, s.n_seg, s.walker_class, s.walker_cell_px, s.walker_keep)
    post = pad(np.ascontiguousarray(post_px), NO_POSTURE)
    post_cells = cell_majority(np.where(post == NO_POSTURE, 8, post), 9)
    post_cells[post_cells == 8] = NO_POSTURE
    heat = heatmaps(kps)
    out = (
        torch.from_numpy(np.ascontiguousarray(x[None]).astype(np.float32)),
        torch.from_numpy(seg.astype(np.int64)),
        torch.from_numpy(post_cells.astype(np.int64)),
        torch.from_numpy(heat),
        torch.from_numpy(kps),
    )
    if not s.v2:
        return out
    depth = depth_cells(pad(np.ascontiguousarray(depth_px), 0))
    return out + (torch.from_numpy(depth), torch.from_numpy(seg_cells2(seg_pad, s.n_seg).astype(np.int64)))


def _same(a: tuple, b: tuple) -> bool:
    """Two samples, bit for bit: the same tensors, dtypes and shapes."""
    return len(a) == len(b) and all(p.dtype == q.dtype and p.shape == q.shape and torch.equal(p, q) for p, q in zip(a, b))


# The loaders that must stay today's with every flag off: augmented v2 (M3's
# split), augmented v1, and val (never augmented).
_TODAY_CONFIGS = (("train", True, True), ("train", True, False), ("val", False, True))


def _compare(a, b, gens: list, frames: int, what: str) -> int:
    """a's samples against b(i, generator)'s, for each (label, generator pair) in gens:
    bit for bit, and the same draws. Returns the samples compared."""
    n = 0
    for label, (ga, gb) in gens:
        a.rng = ga
        for i in range(frames):
            assert _same(a[i], b(i, gb)), f"{what} {label}: frame {i} differs"
            n += 1
        assert ga.calls == gb.calls, f"{what} {label}: the draws differ"
    return n


def _generators(seeds: tuple[int, ...], coins: bool) -> list:
    """Pairs of equal recording generators: one per seed, then (with coins) one per forced coin."""
    gens = [(f"seed {s}", (_Draws(s), _Draws(s))) for s in seeds]
    return gens + ([(f"coin {c}", (_Draws(0, c), _Draws(0, c))) for c in _COINS] if coins else [])


def check_rv_off(root: str | Path, seeds: tuple[int, ...] = (0, 1)) -> int:
    """Each flag off, given or left out, is today's loader: every sample and every
    draw of today's (the reference above), for each loader of _TODAY_CONFIGS; the
    augmented v2 loader also under each forced coin of _COINS (its first three frames:
    two, one and no people)."""
    n = 0
    for split, augment, v2 in _TODAY_CONFIGS:
        for kw in ({}, {"people": "off"}, {"tone": "off"}, {"soft": "off"}, {"people": "off", "tone": "off", "soft": "off"}):
            s = Split(root, split, augment=augment, v2=v2, **kw)
            assert not hasattr(s, "instance"), "instance.u8 read with people off"
            ref = functools.partial(_reference_sample, s)
            n += _compare(s, ref, _generators(seeds, False), len(s), f"{split} {kw}")
            if augment and v2 and not kw:
                n += _compare(s, ref, _generators((), True), 3, f"{split} {kw}")
    return n


def check_rv_against(root: str | Path, path: str | Path, seeds: tuple[int, ...] = (0, 1)) -> int:
    """Every flag off against another dataset.py (e.g. main's before the flags): the same
    samples bit for bit and the same draws, for each loader of _TODAY_CONFIGS, and the
    augmented v2 loader under each forced coin."""
    import importlib.util

    spec = importlib.util.spec_from_file_location("dataset_against", path)
    other = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(other)
    n = 0
    for split, augment, v2 in _TODAY_CONFIGS:
        a, b = Split(root, split, augment=augment, v2=v2), other.Split(root, split, augment=augment, v2=v2)

        def theirs(i, g, b=b):
            b.rng = g
            return b[i]

        n += _compare(a, theirs, _generators(seeds, False), len(a), f"{split} against {path}")
        if augment and v2:
            n += _compare(a, theirs, _generators((), True), 3, f"{split} against {path}")
    return n


def check_rv_order(root: str | Path, seeds: tuple[int, ...] = (0, 1)) -> int:
    """For each of the eight flag settings, the augmented v2 sample is today's with
    exactly the flags' steps put in at RV.1.4's places, bit for bit and draw for
    draw: an off step draws nothing and changes nothing. With every flag on, also
    under each forced coin (the first three frames)."""
    n = 0
    for people in RV_FLAGS:
        for tone in RV_FLAGS:
            for soft in RV_FLAGS:
                s = Split(root, "train", augment=True, v2=True, people=people, tone=tone, soft=soft)
                rv = (people, tone, soft)
                ref = functools.partial(_reference_sample, s, rv=rv)
                n += _compare(s, ref, _generators(seeds, False), len(s), f"people {people} tone {tone} soft {soft}")
                if rv == ("rv1", "rv1", "rv1"):
                    n += _compare(s, ref, _generators((), True), 3, "every flag on")
    return n


def check_rv_people(root: str | Path, seeds: int = 200) -> None:
    """RV-B on the synthetic frames: only person pixels change, each person by its own
    draws (r, c, pattern, in that order), in about half the frames; no person, no change."""
    s = Split(root, "train", augment=True, v2=True, people="rv1")
    two, none = 0, 2  # frame 0 holds two people, frame 2 none (write_synthetic_split)
    x = np.asarray(s.images[two]).astype(np.float32)
    inst = np.asarray(s.instance[two])
    ids = sorted(set(np.unique(inst).tolist()) - {NO_INSTANCE})
    assert ids == [0, 1], ids
    changed = 0
    for seed in range(seeds):
        out = people_rv1(np.random.default_rng(seed), x, inst)
        assert out.dtype == np.float32 and np.isfinite(out).all()
        assert (out[inst == NO_INSTANCE] == x[inst == NO_INSTANCE]).all(), "RV-B changed a pixel that is no person's"
        g = np.random.default_rng(seed)
        if g.random() >= PEOPLE_SHARE:
            assert (out == x).all()
            continue
        changed += 1
        want, draws = x, []
        for k in ids:
            r, c = g.uniform(PEOPLE_R_LO, PEOPLE_R_HI), g.uniform(PEOPLE_C_LO, PEOPLE_C_HI)
            pattern = _reference_texture(g, *x.shape)
            want = np.where(inst == k, want * (r * (1 + c * pattern)), want)
            assert PEOPLE_R_LO <= r <= PEOPLE_R_HI and PEOPLE_C_LO <= c <= PEOPLE_C_HI
            draws.append((r, c, pattern))
        # Each person's pixels are its own draw's (r, c and pattern drawn per person).
        assert (out == want).all(), f"seed {seed}: RV-B is not pixels x r x (1 + c x pattern) per person"
        (ra, ca, pa), (rb, cb, pb) = draws
        assert ra != rb and ca != cb and not np.array_equal(pa, pb), f"seed {seed}: the two people share a draw"
    assert 0.35 * seeds <= changed <= 0.65 * seeds, f"RV-B in {changed} of {seeds} frames, not about half"
    xn, inn = np.asarray(s.images[none]).astype(np.float32), np.asarray(s.instance[none])
    assert (inn == NO_INSTANCE).all()
    for seed in range(20):
        g = _Draws(seed)
        assert (people_rv1(g, xn, inn) == xn).all() and [c[0] for c in g.calls] == ["random"]


def check_rv_soft() -> None:
    """RV-D: the bilinear resize is torch's; the step is the blur, then the resample,
    each at its share and inside its range, and it softens."""
    import torch.nn.functional as F

    rng = np.random.default_rng(7)
    x = rng.uniform(0, 255, (CAMERA_H, CAMERA_W))
    for f in (1.5, 1.7, 2.0, 2.5):
        oh, ow = max(1, round(CAMERA_H / f)), max(1, round(CAMERA_W / f))
        down = F.interpolate(torch.from_numpy(x)[None, None], size=(oh, ow), mode="bilinear", align_corners=False)
        up = F.interpolate(down, size=(CAMERA_H, CAMERA_W), mode="bilinear", align_corners=False)
        assert np.allclose(bilinear(x, oh, ow), down[0, 0].numpy(), atol=1e-9) and np.allclose(resample(x, f), up[0, 0].numpy(), atol=1e-9), f
    assert (resample(np.full((CAMERA_H, CAMERA_W), 77.0), 2.2) == 77.0).all()

    def laplacian_var(a):
        return float(np.var(a[:-2, 1:-1] + a[2:, 1:-1] + a[1:-1, :-2] + a[1:-1, 2:] - 4 * a[1:-1, 1:-1]))

    small = rng.uniform(0, 255, (24, 40))
    blurs = samples = 0
    for seed in range(400):
        g = _Draws(seed)
        out = soft_rv1(g, small)
        names = [(c[0], c[1][:2]) for c in g.calls]
        b = ("uniform", SOFT_SIGMA) in names
        r = ("uniform", SOFT_FACTOR) in names
        blurs, samples = blurs + b, samples + r
        assert [n for n, _ in names] == ["random"] + ["uniform"] * b + ["random"] + ["uniform"] * r
        want = small
        h = np.random.default_rng(seed)
        if h.random() < SOFT_BLUR_SHARE:
            sigma = h.uniform(*SOFT_SIGMA)
            assert SOFT_SIGMA[0] <= sigma <= SOFT_SIGMA[1]
            want = _reference_blur_px(want, sigma)
        if h.random() < SOFT_RESAMPLE_SHARE:
            f = h.uniform(*SOFT_FACTOR)
            assert SOFT_FACTOR[0] <= f <= SOFT_FACTOR[1]
            want = resample(want, f)
        assert np.array_equal(out, want) and out.shape == small.shape
        if b or r:
            assert laplacian_var(out) < laplacian_var(small)
        else:
            assert out is small
    assert 0.4 * 400 <= blurs <= 0.6 * 400 and 0.17 * 400 <= samples <= 0.33 * 400, (blurs, samples)


def check_rv_tone() -> None:
    """RV-C: the curve runs from 0 to 255 through rising knots, its mean about the
    identity; the step is the curve, then the gain, then the clip, in half the frames."""
    curves = np.stack([tone_curve(np.random.default_rng(s).dirichlet(TONE_DIRICHLET)) for s in range(2000)])
    assert (curves[:, 0] == 0).all() and (curves[:, -1] == 255).all() and (np.diff(curves, axis=1) > 0).all()
    assert np.abs(curves.mean(0) - np.array(TONE_KNOTS)).max() < 2.0, curves.mean(0)
    ramp = np.linspace(-50, 300, 351, dtype=np.float32)
    toned = 0
    for seed in range(400):
        out = tone_rv1(np.random.default_rng(seed), ramp)
        h = np.random.default_rng(seed)
        if h.random() >= TONE_SHARE:
            assert out is ramp
            continue
        toned += 1
        images, g = tone_curve(h.dirichlet(TONE_DIRICHLET)), h.uniform(TONE_G_LO, TONE_G_HI)
        assert TONE_G_LO <= g <= TONE_G_HI
        assert np.array_equal(out, np.clip(np.interp(np.clip(ramp, 0, 255), TONE_KNOTS, images) * g, 0, 255))
        assert (np.diff(out) >= 0).all() and out.min() >= 0 and out.max() <= 255 and out[0] == 0
        assert np.isclose(out[np.searchsorted(ramp, 128)], min(255.0, images[2] * g))
    assert 0.4 * 400 <= toned <= 0.6 * 400, toned


def check_rv_split(root: str | Path, bare: str | Path) -> None:
    """The flags' rules in Split: rv1 only on v2's training augmentation, a bad value
    refused, instance.u8 read only with people rv1 (a split without it loads with
    people off), and every flag on keeps the sample's image in 0-1."""
    for kw in ({"split": "val", "augment": False, "v2": True}, {"split": "train", "augment": True, "v2": False}):
        for flag in ("people", "tone", "soft"):
            try:
                Split(root, kw["split"], augment=kw["augment"], v2=kw["v2"], **{flag: "rv1"})
            except ValueError:
                continue
            raise AssertionError(f"{flag} rv1 accepted on {kw}")
    try:
        Split(root, "train", augment=True, v2=True, tone="on")
        raise AssertionError("tone 'on' accepted")
    except ValueError:
        pass
    Split(bare, "train", augment=True, v2=True, tone="rv1", soft="rv1")[0]
    try:
        Split(bare, "train", augment=True, v2=True, people="rv1")
        raise AssertionError("people rv1 loaded a split without instance.u8")
    except FileNotFoundError:
        pass
    s = Split(root, "train", augment=True, v2=True, people="rv1", tone="rv1", soft="rv1")
    for seed in range(4):
        s.rng = np.random.default_rng(seed)
        for i in range(len(s)):
            x = s[i][0]
            assert torch.isfinite(x).all() and x.min() >= 0 and x.max() <= 1


# RV.1's final values, as the pre-registration states them (RV-B, RV-C, RV-D): a
# change is a dated amendment first, then this pin. C2's five endpoints are not
# pinned, only bounded by RV_C2_LIMITS.
_RV1_FINAL = {"PEOPLE_SHARE": 0.5, "PEOPLE_C_LO": 0.2, "TONE_SHARE": 0.5, "TONE_KNOTS": (0.0, 64.0, 128.0, 192.0, 255.0),
              "TONE_DIRICHLET": (4.0, 4.0, 4.0, 4.0), "SOFT_BLUR_SHARE": 0.5, "SOFT_SIGMA": (0.5, 2.0),
              "SOFT_RESAMPLE_SHARE": 0.25, "SOFT_FACTOR": (1.5, 2.5)}


def check_rv_constants() -> None:
    """RV.1's final values as registered; C2's five endpoints inside their outer limits;
    each range the right way round."""
    g = globals()
    for name, value in _RV1_FINAL.items():
        assert g[name] == value, f"{name} {g[name]} is not the registration's {value}"
    for name, (lo, hi) in RV_C2_LIMITS.items():
        assert lo <= g[name] <= hi, f"{name} {g[name]} outside C2's limits [{lo}, {hi}]"
    assert PEOPLE_R_LO < 1 < PEOPLE_R_HI and PEOPLE_C_LO < PEOPLE_C_HI and TONE_G_LO < 1 <= TONE_G_HI
    assert SOFT_SIGMA[0] < SOFT_SIGMA[1] and SOFT_FACTOR[0] < SOFT_FACTOR[1] and len(TONE_KNOTS) == len(TONE_DIRICHLET) + 1


def check_rv(work: str | Path, against: str | Path | None = None) -> None:
    """M3's flags (RV-B, RV-C, RV-D, RV.1.4) on synthetic splits written to a temporary
    folder under `work`: each flag off is today's sample bit for bit (and, with
    `against`, that file's), each step on changes only what it should, in its order."""
    import tempfile
    import time

    t0 = time.time()
    with tempfile.TemporaryDirectory(dir=work) as d:
        root = write_synthetic_split(Path(d) / "data")
        bare = write_synthetic_split(Path(d) / "bare", instance=False)
        check_rv_constants()
        n_off = check_rv_off(root)
        n_against = check_rv_against(root, against) if against else 0
        n_order = check_rv_order(root)
        check_rv_people(root)
        check_rv_soft()
        check_rv_tone()
        check_rv_split(root, bare)
    vs = f", {n_against} against {against}" if against else ""
    print(f"check-rv: OK (each flag off is today's: {n_off} samples and their draws{vs}; the eight settings in RV.1.4's order: "
          f"{n_order} samples; RV-B only on person pixels, per person; RV-D and RV-C at their shares and ranges; {time.time() - t0:.0f} s)")


def cli(argv: list[str]) -> None:
    """The command line (argv without the program's name)."""
    if len(argv) == 2 and argv[0] == "--check":
        check(argv[1])
    elif argv == ["--check-target"]:
        check_target()
    elif len(argv) in (2, 4) and argv[0] == "--check-rv" and (len(argv) == 2 or argv[2] == "--against"):
        check_rv(argv[1], argv[3] if len(argv) == 4 else None)
    else:
        print("usage: dataset.py --check DATA | --check-target | --check-rv WORK [--against DATASET_PY]")
        raise SystemExit(2)


if __name__ == "__main__":
    import sys

    cli(sys.argv[1:])
