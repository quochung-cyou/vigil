"""Contact sheets for looking at the gap: frames, and the network's segmentation over them.

Each tile pair is the frame and, if an infer.py file is given, the frame with
the per-cell class argmax painted over it (person red, floor unpainted, other
classes in their own colours) and the posture argmax of each person cell
written as a letter. A caption names the frame (sequence, frame, label).

    python -I sheet.py --set DIR [--infer X.npz] --out OUT.png [--pick K1,K2,... | --first N] [--cols 4] [--scale 2]
K are positions in the infer file (or frame indices without one).
OUT must lie below perception/real/ or code/target-*/ (safe_out.py, RV.5): a
sheet shows real people and never goes into the repository or the site.
"""

import argparse
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import fg as fgmod  # noqa: E402
import frames as fr  # noqa: E402
import numpy as np  # noqa: E402
import safe_out  # noqa: E402
from PIL import Image, ImageDraw  # noqa: E402

COLOURS = {1: (60, 120, 255), 2: (255, 200, 0), 3: (255, 0, 0), 4: (0, 255, 0), 5: (255, 0, 255), 6: (0, 220, 220), 7: (255, 128, 0)}
LETTERS = "BbEStCLF"  # LyingInBed, SittingInBed, bed Edge, Standing, walking (t), Chair, Lying on floor, sitting on Floor


def overlay(img: np.ndarray, seg: np.ndarray | None, post: np.ndarray | None, alpha: float = 0.45) -> Image.Image:
    rgb = np.repeat(img[..., None], 3, -1).astype(np.float32)
    if seg is not None:
        # The grid starts PAD_TOP px above the image: shift so cells sit where they belong.
        full = np.kron(seg.argmax(0), np.ones((fr.STRIDE, fr.STRIDE), np.int64))[fr.PAD_TOP : fr.PAD_TOP + fr.H]
        for c, col in COLOURS.items():
            m = full == c
            rgb[m] = (1 - alpha) * rgb[m] + alpha * np.asarray(col, np.float32)
    im = Image.fromarray(np.clip(rgb, 0, 255).astype(np.uint8))
    if seg is not None and post is not None:
        d = ImageDraw.Draw(im)
        lab = seg.argmax(0)
        pa = post.argmax(0)
        for gy in range(0, lab.shape[0], 2):
            for gx in range(0, lab.shape[1], 2):
                if lab[gy, gx] == fr.SEG_PERSON:
                    d.text((gx * fr.STRIDE, gy * fr.STRIDE - fr.PAD_TOP), LETTERS[pa[gy, gx]], fill=(255, 255, 255))
    return im


def caption(s, i: int) -> str:
    if isinstance(s, fr.RealSet):
        r = s.rows[i]
        return f"{r['sequence']} f{r['frame']} label {r['label']}"
    m = s.meta[i]
    return f"sim {i} " + ",".join(p["posture"][:8] for p in m.get("people", []))


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--set", type=Path, required=True)
    ap.add_argument("--infer", type=Path)
    ap.add_argument("--fg", type=Path, help="fg.py masks: their outline in green on the frame")
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--pick", default="")
    ap.add_argument("--first", type=int, default=8)
    ap.add_argument("--cols", type=int, default=4)
    ap.add_argument("--scale", type=int, default=2)
    a = ap.parse_args(argv)
    safe_out.check(a.out)
    s = fr.open_set(a.set)
    z = fr.load_infer(a.infer) if a.infer else None
    fgm = {}
    if a.fg:
        ix, masks = fgmod.load(a.fg)
        fgm = {int(i): masks[k] for k, i in enumerate(ix)}
    n_avail = len(z["index"]) if z is not None else len(s)
    picks = [int(k) for k in a.pick.split(",") if k] or list(range(min(a.first, n_avail)))
    tiles = []
    for k in picks:
        i = int(z["index"][k]) if z is not None else k
        img = np.asarray(s.images[i])
        left = Image.fromarray(img).convert("RGB")
        if i in fgm:
            m = fgm[i]
            edge = m & ~fgmod._erode(m)
            arr = np.asarray(left).copy()
            arr[edge] = (0, 255, 0)
            left = Image.fromarray(arr)
        right = overlay(img, z["seg"][k].astype(np.float32), z["posture"][k].astype(np.float32)) if z is not None else None
        tile = Image.new("RGB", (fr.W * (2 if right else 1), fr.H + 12), (0, 0, 0))
        tile.paste(left, (0, 12))
        if right:
            tile.paste(right, (fr.W, 12))
        ImageDraw.Draw(tile).text((2, 0), f"[{k}] " + caption(s, i), fill=(255, 255, 0))
        tiles.append(tile)
    cols = max(1, min(a.cols, len(tiles)))
    rows = -(-len(tiles) // cols)
    tw, th = tiles[0].size
    sheet = Image.new("RGB", (cols * tw, rows * th), (40, 40, 40))
    for j, t in enumerate(tiles):
        sheet.paste(t, ((j % cols) * tw, (j // cols) * th))
    if a.scale != 1:
        sheet = sheet.resize((sheet.width * a.scale, sheet.height * a.scale), Image.NEAREST)
    sheet.save(a.out)
    print(f"{a.out}: {len(tiles)} tiles")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
