"""A stand-in for the missing person masks of a real set: change against the empty room.

UR Fall's ceiling camera is static, its fall sequences share one room, and
each shows one person, so the person is what differs from the room.

- The room (`--background room`, the default): the per-pixel median of
  PER_SEQ frames spread evenly over every sequence of the set, each sequence
  weighing the same. A person occupies any one pixel in far fewer than half of
  them (they walk, sit and lie in different places per sequence), so the
  median is the empty room. Each frame's background is the room scaled to the
  frame's median grey (the camera's exposure varies).
- Per sequence (`--background seq`): the median of the sequence's frames at
  least GAP away. It fails where the person stays in one place for most of
  the sequence (the lying frames then sit in the empty frames' background),
  so it is kept only for comparison.

The mask is |frame - background| > THRESH, opened (3 x 3) to drop speckle,
then its largest 8-connected component if at least MIN_AREA pixels (else
empty: no one in view). Shadows the person casts are part of it.

Diagnosis only (no product use): it gives "where the one real person is" to
score the network's person cells against, and "no one in view" frames on
which every person reported is false.

    python -I fg.py --set DIR [--frames I1,I2,... | --steps 6] [--background room|seq] --out OUT.npz
OUT must lie below perception/real/ or code/target-*/ (safe_out.py, RV.5): the
masks are the shapes of real people.
"""

import argparse
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import frames as fr  # noqa: E402
import numpy as np  # noqa: E402
import safe_out  # noqa: E402

GAP = 45  # 1.5 s at 30 Hz [D]
EVERY = 3
PER_SEQ = 24  # frames per sequence in the room median [D]
THRESH = 25.0  # grey levels [D]
MIN_AREA = 300  # pixels [D]: a person seen from 2-3 m covers thousands


def seq_background(stack: np.ndarray, i: int, gap: int = GAP, every: int = EVERY) -> np.ndarray:
    """Median of stack[j] for |j - i| >= gap (every `every`-th); the whole stack if none qualify."""
    far = [j for j in range(0, len(stack), every) if abs(j - i) >= gap]
    pick = stack[far] if far else stack[::every]
    return np.median(pick.astype(np.float32), axis=0)


def room_background(s: "fr.RealSet", names: list[str] | None = None, per_seq: int = PER_SEQ) -> np.ndarray:
    """Per-pixel median of `per_seq` frames spread evenly over each sequence (of `names`, default all)."""
    pick = []
    for name, idx in s.sequences().items():
        if names is None or name in names:
            pick += [idx[int(k)] for k in np.linspace(0, len(idx) - 1, min(per_seq, len(idx)))]
    return np.median(np.asarray(s.images[sorted(pick)]).astype(np.float32), axis=0)


SESSION_GREY = 6.0  # mean |difference| of two sequences' medians, grey levels, below which they share a room set-up [D]


def sessions(s: "fr.RealSet", tol: float = SESSION_GREY) -> tuple[dict[str, list[str]], dict]:
    """Each sequence's session: the sequences whose median frames (exposure-matched)
    differ from its own by less than `tol` on average (the camera or the room moved
    between recording sessions). Returns (session of each sequence, the distance table)."""
    meds = {n: room_background(s, [n]) for n in s.sequences()}
    names = sorted(meds)
    dist = {a: {b: float(np.abs(matched(meds[b], meds[a]) - meds[a]).mean()) for b in names} for a in names}
    return {a: [b for b in names if dist[a][b] < tol] for a in names}, dist


def matched(bg: np.ndarray, img: np.ndarray) -> np.ndarray:
    """The background at the frame's exposure: scaled to the frame's median grey."""
    return bg * (float(np.median(img)) / max(float(np.median(bg)), 1.0))


def _erode(m: np.ndarray) -> np.ndarray:
    p = np.pad(m, 1, constant_values=False)
    out = np.ones_like(m)
    for dy in range(3):
        for dx in range(3):
            out &= p[dy : dy + m.shape[0], dx : dx + m.shape[1]]
    return out


def _dilate(m: np.ndarray) -> np.ndarray:
    p = np.pad(m, 1, constant_values=False)
    out = np.zeros_like(m)
    for dy in range(3):
        for dx in range(3):
            out |= p[dy : dy + m.shape[0], dx : dx + m.shape[1]]
    return out


def components(m: np.ndarray, eight: bool = True) -> tuple[np.ndarray, int]:
    """Connected components of a boolean mask: (labels with 0 = none, count)."""
    lab = np.zeros(m.shape, np.int32)
    n = 0
    h, w = m.shape
    steps = [(-1, -1), (-1, 0), (-1, 1), (0, -1), (0, 1), (1, -1), (1, 0), (1, 1)] if eight else [(-1, 0), (0, -1), (0, 1), (1, 0)]
    for y0, x0 in zip(*np.nonzero(m)):
        if lab[y0, x0]:
            continue
        n += 1
        lab[y0, x0] = n
        stack = [(y0, x0)]
        while stack:
            y, x = stack.pop()
            for dy, dx in steps:
                yy, xx = y + dy, x + dx
                if 0 <= yy < h and 0 <= xx < w and m[yy, xx] and not lab[yy, xx]:
                    lab[yy, xx] = n
                    stack.append((yy, xx))
    return lab, n


MIN_PART = 100  # pixels: a further piece of the same body (dark clothes on a dark chair split the change) [D]
NEAR_PX = 30  # a piece within this many pixels of the largest component's box belongs to it [D]


def person_mask(img: np.ndarray, bg: np.ndarray, thresh: float = THRESH, min_area: int = MIN_AREA) -> np.ndarray:
    """The largest changed component (at least `min_area` px) and every piece of at
    least MIN_PART px whose box lies within NEAR_PX of its box; empty if none."""
    m = np.abs(img.astype(np.float32) - bg) > thresh
    m = _dilate(_erode(m))
    lab, n = components(m)
    if n == 0:
        return np.zeros_like(m)
    sizes = np.bincount(lab.ravel())[1:]
    k = int(sizes.argmax()) + 1
    if sizes[k - 1] < min_area:
        return np.zeros_like(m)

    def box(j):
        ys, xs = np.nonzero(lab == j)
        return ys.min(), xs.min(), ys.max(), xs.max()

    y0, x0, y1, x1 = box(k)
    keep = [k]
    for j in range(1, n + 1):
        if j != k and sizes[j - 1] >= MIN_PART:
            a0, b0, a1, b1 = box(j)
            if a0 <= y1 + NEAR_PX and a1 >= y0 - NEAR_PX and b0 <= x1 + NEAR_PX and b1 >= x0 - NEAR_PX:
                keep.append(j)
    return np.isin(lab, keep)


def masks(s: "fr.RealSet", picks: list[int], mode: str = "room") -> np.ndarray:
    out = np.zeros((len(picks), fr.H, fr.W), bool)
    seq_of = {i: (name, pos) for name, idx in s.sequences().items() for pos, i in enumerate(idx)}
    if mode == "room":
        sess, _ = sessions(s)
        rooms: dict[tuple, np.ndarray] = {}
        for k, i in enumerate(picks):
            key = tuple(sess[seq_of[i][0]])
            if key not in rooms:
                rooms[key] = room_background(s, list(key))
            img = np.asarray(s.images[i])
            out[k] = person_mask(img, matched(rooms[key], img))
        return out
    stacks: dict[str, np.ndarray] = {}
    for k, i in enumerate(picks):
        name, pos = seq_of[i]
        if name not in stacks:
            stacks[name] = np.asarray(s.images[s.sequences()[name]])
        out[k] = person_mask(np.asarray(s.images[i]), seq_background(stacks[name], pos))
    return out


def load(path: Path) -> tuple[np.ndarray, np.ndarray]:
    z = np.load(path)
    n, h, w = z["shape"]
    return z["index"], np.unpackbits(z["mask"], axis=-1)[..., :w].astype(bool).reshape(n, h, w)


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--set", type=Path, required=True)
    ap.add_argument("--frames", default="")
    ap.add_argument("--steps", type=int, default=0)
    ap.add_argument("--background", choices=["room", "seq"], default="room")
    ap.add_argument("--out", type=Path, required=True)
    a = ap.parse_args(argv)
    safe_out.check(a.out)
    if a.out.exists():
        raise SystemExit(f"{a.out} exists")
    s = fr.RealSet(a.set)
    if a.background == "room":
        sess, dist = sessions(s)
        names = sorted(dist)
        print("median-frame distance (grey levels):")
        print("        " + " ".join(n[-2:].rjust(5) for n in names))
        for x in names:
            print(f"{x} " + " ".join(f"{dist[x][y]:5.1f}" for y in names) + f"   session: {','.join(n[-2:] for n in sess[x])}")
    picks = [int(k) for k in a.frames.split(",") if k] if a.frames else s.steps(a.steps or 6)
    m = masks(s, picks, a.background)
    np.savez_compressed(a.out, index=np.asarray(picks, np.int64), mask=np.packbits(m, axis=-1), shape=np.asarray(m.shape), background=np.asarray(a.background))
    print(f"{a.out}: {len(picks)} masks ({a.background}), {int((m.reshape(len(m), -1).sum(1) > 0).sum())} with someone in view")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
