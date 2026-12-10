"""Image statistics of frame sets, side by side: what a sensor or render model would have to match.

Per frame (8-bit grey, 320 x 180):
- grey level: mean, standard deviation, 1st / 50th / 99th percentiles,
  share of pixels at or below 8 (black) and at or above 250 (saturated);
- noise: Immerkaer's estimate (J. Immerkaer, "Fast noise variance estimation",
  Computer Vision and Image Understanding 64(2):300-302, 1996) over the flattest
  half of the pixels (Sobel magnitude below its median), grey levels;
- sharpness: mean Sobel gradient magnitude, and the variance of the Laplacian;
- spectrum: the slope of the radially averaged log power spectrum against log
  frequency, 0.02-0.35 cycles per pixel (natural images: about -2);
- falloff: mean grey of 4 rings around the image centre (0-25-50-75-100 % of
  the half diagonal), over the frame mean;
- the person (where a mask is given: a rendered split's labels, or fg.py's
  change masks on a real set): its mean grey over the rest of the frame's,
  its share of the frame, and its own standard deviation over its mean
  (texture: clothes, folds).

Summary per set: the median and the 10th / 90th percentiles of each statistic.

The box clip (RV-B, row R2): on a real set whose index rows carry label "boxes" (CAUCAFall's), the person's pixels
are fg.py's change mask inside the frame's label box grown by GROW_PX on every side. A frame keeps no person
statistics when it has no box (no one in view), more than one box (the mask is one component and could be either
person), no mask, no mask pixel inside the grown box, or less than half of the mask's pixels inside it; its other
statistics stay. The JSON gives each set's clip counts: the frames kept, those left out by reason, and the frames
kept per subject and lighting (C2's minimum counts infrared frames per development subject). `--lighting ir` keeps
only the real frames whose rows say "ir" (RV-B measures the development subjects' infrared frames), before any
sample. A CAUCAFall set needs `--c1` (c1.py `for_set`), as every CAUCAFall reader does.

    python -I imstats.py --set NAME=DIR[:fg=F.npz] [--set ...] [--sample K --seed S | --steps 6] [--lighting ir|colour] [--c1 C1.json] --out-json OUT.json --out-md OUT.md
"""

import argparse
import json
import sys
from collections import Counter
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import c1 as c1mod  # noqa: E402
import fg as fgmod  # noqa: E402
import frames as fr  # noqa: E402
import numpy as np  # noqa: E402

GROW_PX = 8  # RV-B: the label box grown by 8 px [D: two grid cells, room for the box's own error]
INSIDE_MIN = 0.5  # RV-B: a frame needs at least half of its mask's pixels inside the grown box [D]
LEFT_OUT = ("no box", "more than one box", "no mask", "no mask pixel inside the box", "less than half of the mask inside the box")

LAP = np.array([[1, -2, 1], [-2, 4, -2], [1, -2, 1]], np.float32)


def conv3(x: np.ndarray, k: np.ndarray) -> np.ndarray:
    """'valid' 3 x 3 correlation."""
    h, w = x.shape
    out = np.zeros((h - 2, w - 2), np.float32)
    for dy in range(3):
        for dx in range(3):
            out += k[dy, dx] * x[dy : dy + h - 2, dx : dx + w - 2]
    return out


def sobel(x: np.ndarray) -> np.ndarray:
    gx = conv3(x, np.array([[-1, 0, 1], [-2, 0, 2], [-1, 0, 1]], np.float32))
    gy = conv3(x, np.array([[-1, -2, -1], [0, 0, 0], [1, 2, 1]], np.float32))
    return np.hypot(gx, gy)


def noise_sigma(x: np.ndarray) -> float:
    """Immerkaer's estimator over the flattest half of the interior pixels."""
    r = np.abs(conv3(x, LAP))
    g = sobel(x)
    flat = g <= np.median(g)
    return float(np.sqrt(np.pi / 2) / 6.0 * r[flat].mean()) if flat.any() else float("nan")


def spectrum_slope(x: np.ndarray, lo: float = 0.02, hi: float = 0.35) -> float:
    h, w = x.shape
    win = np.outer(np.hanning(h), np.hanning(w)).astype(np.float32)
    p = np.abs(np.fft.fftshift(np.fft.fft2((x - x.mean()) * win))) ** 2
    fy = np.fft.fftshift(np.fft.fftfreq(h))[:, None]
    fx = np.fft.fftshift(np.fft.fftfreq(w))[None, :]
    f = np.hypot(fx, fy)
    bins = np.geomspace(lo, hi, 16)
    cs, ps = [], []
    for a, b in zip(bins[:-1], bins[1:]):
        m = (f >= a) & (f < b)
        if m.any():
            cs.append(np.log(np.sqrt(a * b)))
            ps.append(np.log(p[m].mean() + 1e-12))
    return float(np.polyfit(cs, ps, 1)[0]) if len(cs) > 3 else float("nan")


_R = None


def rings(x: np.ndarray) -> list[float]:
    global _R
    if _R is None:
        ys, xs = np.mgrid[0 : fr.H, 0 : fr.W]
        _R = np.hypot(ys - (fr.H - 1) / 2, xs - (fr.W - 1) / 2) / np.hypot((fr.H - 1) / 2, (fr.W - 1) / 2)
    m = max(float(x.mean()), 1e-6)
    return [float(x[(_R >= a) & (_R < b + 1e-9)].mean() / m) for a, b in ((0, 0.25), (0.25, 0.5), (0.5, 0.75), (0.75, 1.0))]


def frame_stats(img: np.ndarray, person: np.ndarray | None) -> dict:
    x = img.astype(np.float32)
    d = {
        "mean": float(x.mean()),
        "std": float(x.std()),
        "p01": float(np.percentile(x, 1)),
        "p50": float(np.percentile(x, 50)),
        "p99": float(np.percentile(x, 99)),
        "black": float((img <= 8).mean()),
        "saturated": float((img >= 250).mean()),
        "noise": noise_sigma(x),
        "gradient": float(sobel(x).mean()),
        "laplacian_var": float(conv3(x, LAP).var()),
        "spectrum_slope": spectrum_slope(x),
    }
    for k, v in enumerate(rings(x)):
        d[f"ring{k}"] = v
    if person is not None and person.any() and (~person).any():
        rest = float(x[~person].mean())
        pm = float(x[person].mean())
        d["person_over_rest"] = pm / max(rest, 1e-6)
        d["person_share"] = float(person.mean())
        d["person_cv"] = float(x[person].std() / max(pm, 1e-6))
    return d


KEYS = ["mean", "std", "p01", "p50", "p99", "black", "saturated", "noise", "gradient", "laplacian_var", "spectrum_slope", "ring0", "ring1", "ring2", "ring3", "person_over_rest", "person_share", "person_cv"]


def summarise(rows: list[dict]) -> dict:
    out = {"frames": len(rows)}
    for k in KEYS:
        v = np.array([r[k] for r in rows if k in r and np.isfinite(r[k])], np.float64)
        out[k] = None if len(v) == 0 else {"n": int(len(v)), "p10": float(np.percentile(v, 10)), "p50": float(np.percentile(v, 50)), "p90": float(np.percentile(v, 90))}
    return out


def box_clip(mask: np.ndarray | None, boxes: list) -> tuple[np.ndarray | None, str | None]:
    """RV-B's person pixels on a labelled real frame: the change mask inside the frame's one label box grown by
    GROW_PX, or None with the reason (LEFT_OUT) the frame keeps no person statistics."""
    if not boxes:
        return None, "no box"
    if len(boxes) > 1:
        return None, "more than one box"
    if mask is None or not mask.any():
        return None, "no mask"
    x0, y0, x1, y1 = boxes[0]
    inside = mask & fr.box_mask([[x0 - GROW_PX, y0 - GROW_PX, x1 + GROW_PX, y1 + GROW_PX]])
    n = int(inside.sum())
    if n == 0:
        return None, "no mask pixel inside the box"
    if n < INSIDE_MIN * int(mask.sum()):
        return None, "less than half of the mask inside the box"
    return inside, None


def set_rows(spec: str, sample: int, seed: int, steps: int, lighting: str | None = None, c1_path=None) -> tuple[str, list[dict], dict | None]:
    """A set's per-frame statistics, and its box clip's counts (None where the clip does not apply)."""
    name, rest = spec.split("=", 1)
    path, _, opt = rest.partition(":fg=")
    s = fr.open_set(Path(path))
    if isinstance(s, fr.RealSet):
        c1mod.for_set(c1_path, Path(path))
        idx = s.steps(steps) if steps else list(range(len(s)))
        if lighting is not None:
            if not all("lighting" in r for r in s.rows):
                raise SystemExit(f"refused: --lighting {lighting}: {name}'s rows carry no lighting")
            idx = [i for i in idx if s.rows[i]["lighting"] == lighting]
    else:
        idx = list(range(len(s)))
    if sample and sample < len(idx):
        idx = sorted(np.random.default_rng(seed).choice(idx, size=sample, replace=False).tolist())
    masks = {}
    if opt:
        fi, fm = fgmod.load(Path(opt))
        masks = {int(i): m for i, m in zip(fi, fm)}
    labelled = isinstance(s, fr.RealSet) and bool(opt) and all("boxes" in r for r in s.rows)
    why, kept = Counter(), Counter()
    rows = []
    for i in idx:
        if isinstance(s, fr.SimSplit):
            person = np.asarray(s.seg[i]) == fr.SEG_PERSON
        elif labelled:
            person, reason = box_clip(masks.get(i), s.rows[i]["boxes"])
            if reason is None:
                kept[(s.rows[i].get("subject", "-"), s.rows[i].get("lighting", "-"))] += 1
            else:
                why[reason] += 1
        else:
            person = masks.get(i)
        rows.append(frame_stats(np.asarray(s.images[i]), person))
    clip = None
    if labelled:
        by: dict[str, dict[str, int]] = {}
        for (subject, light), n in sorted(kept.items()):
            by.setdefault(subject, {})[light] = n
        clip = {"grow_px": GROW_PX, "kept": sum(kept.values()), "left_out": {r: why[r] for r in LEFT_OUT}, "kept_by_subject_lighting": by}
    return name, rows, clip


def markdown(sets: dict) -> str:
    names = list(sets)
    lines = ["| statistic | " + " | ".join(names) + " |", "|" + "---|" * (1 + len(names))]
    for k in KEYS:
        cells = []
        for n in names:
            v = sets[n][k]
            cells.append("–" if v is None else f"{v['p50']:.3g} ({v['p10']:.3g}–{v['p90']:.3g})")
        lines.append(f"| {k} | " + " | ".join(cells) + " |")
    lines.append("| frames | " + " | ".join(str(sets[n]["frames"]) for n in names) + " |")
    return "\n".join(lines) + "\n"


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--set", action="append", required=True)
    ap.add_argument("--sample", type=int, default=0)
    ap.add_argument("--seed", type=int, default=0)
    ap.add_argument("--steps", type=int, default=0)
    ap.add_argument("--lighting", choices=["ir", "colour"])
    ap.add_argument("--c1", type=Path, help="Amendment C1's file, for a CAUCAFall set (RV.11)")
    ap.add_argument("--out-json", type=Path, required=True)
    ap.add_argument("--out-md", type=Path, required=True)
    a = ap.parse_args(argv)
    sets, clips = {}, {}
    for spec in a.set:
        name, rows, clip = set_rows(spec, a.sample, a.seed, a.steps, a.lighting, a.c1)
        sets[name] = summarise(rows)
        if clip is not None:
            sets[name]["person_clip"] = clips[name] = clip
        print(f"{name}: {len(rows)} frames" + (f", the box clip keeps a person in {clip['kept']}" if clip else ""), flush=True)
    a.out_json.write_text(json.dumps(sets, indent=1) + "\n")
    notes = "".join(f"\n{n}: the box clip (label box grown by {c['grow_px']} px) keeps a person in {c['kept']} frames; left out: " + ", ".join(f"{r} {k}" for r, k in c["left_out"].items()) + "." for n, c in clips.items())
    a.out_md.write_text("Median (10th–90th percentile) per frame.\n\n" + markdown(sets) + notes + ("\n" if notes else ""))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
