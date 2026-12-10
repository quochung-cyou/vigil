"""Probes of the gap: move frames part of the way between the domains and see what the network does.

Each probe writes a new frame set that infer.py and attrib.py read as they read
the originals, so the same counts compare the original and the probed frames.

Photometric probes (`photo`), on a rendered split (labels unchanged) or on a
real set (its change masks unchanged); transforms, comma-separated, in order:
- blur:S        Gaussian blur, sigma S px;
- sharpen:A     unsharp mask, amount A over a sigma-1 blur;
- tone:REF      grey levels mapped so their distribution is REF's (histogram
                matching, pooled over REF's frames): REF a set directory;
- noise:S       Gaussian noise, sigma S grey levels (seeded per frame);
- vflip, hflip, rot180   layout probes (labels and masks follow);
- jpeg:Q        JPEG encode and decode at quality Q (PIL): the block artefacts of a
                compressed video stream (a DVR's H.264 is not JPEG; a stand-in);
- texture:C     person pixels (rendered split only) multiplied by
                (1 + C x pattern), pattern dataset.py `texture` (gratings and
                blocks, in [-1, 1]), one per frame: clothes the renders lack.

The floor-plane probe (`reproject`): a real frame of someone lying on the floor,
seen from straight above, carried into the product camera's view. The floor is a
plane, so each product pixel's ray meets it at one point, which the overhead
camera saw at one pixel (a pinhole straight down, focal F_UR px, H_UR m above
the floor); a lying body is near-planar (about 0.25 m thick), so its pixels move
with the floor. The change-mask pixels (the person, dilated by MASK_GROW px)
are pasted onto a rendered frame with no one in it, on free floor, at the
render's floor brightness there. The mask is the person truth of the new
frame. This separates the viewpoint from the appearance: the person keeps their
real clothes and visible-light look, and loses only the overhead view.

    python -I probes.py photo --src DIR [--fg F.npz] --transforms T1,T2 --out DIR [--sample K --seed S]
    python -I probes.py reproject --real DIR --fg F.npz --base SIMDIR --out DIR [--labels 1] [--placements N]
--out must lie below perception/real/ or code/target-*/ (safe_out.py, RV.5). A probe of a real
set carries its prepared.json (CAUCAFall's C1 record, RV.11) along with its index rows.
"""

import argparse
import json
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import fg as fgmod  # noqa: E402
import frames as fr  # noqa: E402
import numpy as np  # noqa: E402
import safe_out  # noqa: E402

REPO = HERE.parents[2]

# The product camera (vigil-world devices.rs `sensors`, vigil-hw room.rs INSTALL, calib.rs from_hfov).
CAM_POS = np.array([4.38, 0.12, 2.36])
CAM_AXIS = np.array([-0.62, 0.55, -0.56])
CAM_HFOV_DEG = 102.0
# UR Fall's camera 1 as a nadir pinhole on the 320 x 180 band [D]: Kinect for Windows' colour
# camera, 57 degrees horizontal (Microsoft's sensor specification); H_UR from a dev frame of a
# person lying straight (about 1.7 m spanning about 170 px).
F_UR = 160.0 / np.tan(np.radians(57.0 / 2))
H_UR = 2.9
MASK_GROW = 3
PLACEMENTS = [(2.7, 1.3), (3.0, 1.8), (2.4, 2.4), (2.2, 1.0), (3.4, 2.4)]


def carry_prepared(src: Path, out: Path) -> None:
    """A real set's prepared.json (the C1 it was prepared with, RV.11) goes along with its rows into the probe."""
    if (src / "prepared.json").is_file():
        (out / "prepared.json").write_bytes((src / "prepared.json").read_bytes())


def gaussian_blur(x: np.ndarray, sigma: float) -> np.ndarray:
    r = max(1, int(np.ceil(3 * sigma)))
    k = np.exp(-0.5 * (np.arange(-r, r + 1) / sigma) ** 2)
    k /= k.sum()
    p = np.pad(x, r, mode="reflect")
    rows = np.stack([np.convolve(row, k, mode="valid") for row in p])
    return np.stack([np.convolve(col, k, mode="valid") for col in rows.T]).T


def tone_map(src_grey: np.ndarray, ref_grey: np.ndarray) -> np.ndarray:
    """A 256-entry lookup that sends src's grey distribution onto ref's (histogram matching)."""
    s = np.cumsum(np.bincount(src_grey.ravel(), minlength=256)).astype(np.float64)
    r = np.cumsum(np.bincount(ref_grey.ravel(), minlength=256)).astype(np.float64)
    s /= s[-1]
    r /= r[-1]
    return np.clip(np.searchsorted(r, s, side="left"), 0, 255).astype(np.uint8)


def jpeg(x: np.ndarray, quality: int) -> np.ndarray:
    import io

    from PIL import Image

    buf = io.BytesIO()
    Image.fromarray(np.clip(np.rint(x), 0, 255).astype(np.uint8)).save(buf, format="JPEG", quality=quality)
    return np.asarray(Image.open(io.BytesIO(buf.getvalue())).convert("L")).astype(np.float32)


def texture(rng: np.random.Generator) -> np.ndarray:
    """dataset.py's surface pattern (imported from perception/, the training code)."""
    sys.path.insert(0, str(REPO / "perception"))
    import dataset  # noqa: E402

    return dataset.texture(rng, fr.H, fr.W)


def apply(img: np.ndarray, person: np.ndarray | None, steps: list[tuple[str, str]], rng: np.random.Generator, tones: dict) -> np.ndarray:
    x = img.astype(np.float32)
    for name, arg in steps:
        if name == "blur":
            x = gaussian_blur(x, float(arg))
        elif name == "sharpen":
            x = x + float(arg) * (x - gaussian_blur(x, 1.0))
        elif name == "noise":
            x = x + rng.normal(0, float(arg), x.shape)
        elif name == "tone":
            x = tones[arg][np.clip(x, 0, 255).astype(np.uint8)].astype(np.float32)
        elif name == "jpeg":
            x = jpeg(x, int(arg))
        elif name == "texture":
            if person is not None and person.any():
                x = np.where(person, x * (1 + float(arg) * texture(rng)), x)
        elif name in ("vflip", "hflip", "rot180"):
            pass  # geometric: applied to images and labels alike in `geometric`
        else:
            raise SystemExit(f"unknown transform {name}")
    return np.clip(np.rint(x), 0, 255).astype(np.uint8)


def geometric(a: np.ndarray, steps: list[tuple[str, str]]) -> np.ndarray:
    for name, _ in steps:
        if name == "vflip":
            a = a[::-1]
        elif name == "hflip":
            a = a[:, ::-1]
        elif name == "rot180":
            a = a[::-1, ::-1]
    return np.ascontiguousarray(a)


def parse(spec: str) -> list[tuple[str, str]]:
    out = []
    for t in spec.split(","):
        name, _, arg = t.partition(":")
        out.append((name, arg))
    return out


def photo(a) -> int:
    s = fr.open_set(a.src)
    steps = parse(a.transforms)
    idx =list(range(len(s))) if not a.sample else sorted(np.random.default_rng(a.seed).choice(len(s), size=min(a.sample, len(s)), replace=False).tolist())
    if isinstance(s, fr.RealSet) and a.steps:
        idx = s.steps(a.steps)
    tones = {}
    for n, arg in steps:
        if n == "tone" and arg not in tones:
            ref = fr.open_set(Path(arg))
            pick = np.linspace(0, len(ref) - 1, min(400, len(ref))).astype(int)
            src = np.asarray(s.images[idx[:: max(1, len(idx) // 400)]])
            tones[arg] = tone_map(src, np.asarray(ref.images[sorted(set(pick.tolist()))]))
    final = Path(a.out)
    if final.exists():
        raise SystemExit(f"{final} exists")
    out = final.with_name(final.name + ".part")
    out.mkdir(parents=True, exist_ok=False)
    masks = {}
    if a.fg:
        fi, fm = fgmod.load(a.fg)
        masks = {int(i): m for i, m in zip(fi, fm)}
    if isinstance(s, fr.SimSplit):
        with open(out / "images.u8", "wb") as im, open(out / "seg.u8", "wb") as sg, open(out / "posture.u8", "wb") as po, open(out / "instance.u8", "wb") as ins, open(out / "meta.jsonl", "w") as me:
            for i in idx:
                person = np.asarray(s.seg[i]) == fr.SEG_PERSON
                rng = np.random.default_rng([a.seed, i])
                im.write(geometric(apply(np.asarray(s.images[i]), person, steps, rng, tones), steps).tobytes())
                for f, arr in ((sg, s.seg), (po, s.posture), (ins, s.instance)):
                    f.write(geometric(np.asarray(arr[i]), steps).tobytes())
                m = dict(s.meta[i])
                m["probe_source"] = i
                me.write(json.dumps(m) + "\n")
    else:
        new_masks = []
        with open(out / "frames.u8", "wb") as im, open(out / "index.jsonl", "w") as ix:
            for k, i in enumerate(idx):
                rng = np.random.default_rng([a.seed, i])
                im.write(geometric(apply(np.asarray(s.images[i]), None, steps, rng, tones), steps).tobytes())
                ix.write(json.dumps(s.rows[i]) + "\n")
                if masks:
                    new_masks.append(geometric(masks[i], steps))
        if masks:
            m = np.stack(new_masks)
            np.savez_compressed(out / "fg.npz", index=np.arange(len(idx), dtype=np.int64), mask=np.packbits(m, axis=-1), shape=np.asarray(m.shape), background=np.asarray("probe"))
    carry_prepared(Path(a.src), out)
    (out / "probe.json").write_text(json.dumps({"src": str(Path(a.src).resolve()), "transforms": a.transforms, "frames": len(idx), "seed": a.seed}, indent=1) + "\n")
    out.rename(final)
    print(f"{final}: {len(idx)} frames, {a.transforms}")
    return 0


def product_rays() -> tuple[np.ndarray, np.ndarray]:
    """Floor points (x, y) met by each product pixel's centre ray, and where they exist."""
    axis = CAM_AXIS / np.linalg.norm(CAM_AXIS)
    right = np.cross(axis, [0.0, 0.0, 1.0])
    right /= np.linalg.norm(right)
    down = np.cross(axis, right)
    f = (fr.W / 2) / np.radians(CAM_HFOV_DEG / 2)
    v, u = np.mgrid[0 : fr.H, 0 : fr.W].astype(np.float64) + 0.5
    dx, dy = u - fr.W / 2, v - fr.H / 2
    r = np.hypot(dx, dy)
    th = r / f
    with np.errstate(invalid="ignore", divide="ignore"):
        cx, cy = np.where(r > 0, dx / r, 0.0), np.where(r > 0, dy / r, 0.0)
    ray = np.cos(th)[..., None] * axis + np.sin(th)[..., None] * (cx[..., None] * right + cy[..., None] * down)
    ok = ray[..., 2] < -1e-6
    t = np.where(ok, -CAM_POS[2] / np.where(ok, ray[..., 2], -1.0), 0.0)
    pts = CAM_POS[:2] + t[..., None] * ray[..., :2]
    return pts, ok


def sample(img: np.ndarray, uu: np.ndarray, vv: np.ndarray) -> tuple[np.ndarray, np.ndarray]:
    """Bilinear samples of img at pixel coordinates (pixel centres at +0.5), and where defined."""
    x, y = uu - 0.5, vv - 0.5
    x0, y0 = np.floor(x).astype(int), np.floor(y).astype(int)
    ok = (x0 >= 0) & (y0 >= 0) & (x0 + 1 < img.shape[1]) & (y0 + 1 < img.shape[0])
    x0c, y0c = np.clip(x0, 0, img.shape[1] - 2), np.clip(y0, 0, img.shape[0] - 2)
    ax, ay = x - x0c, y - y0c
    im = img.astype(np.float64)
    v = (im[y0c, x0c] * (1 - ax) * (1 - ay) + im[y0c, x0c + 1] * ax * (1 - ay) + im[y0c + 1, x0c] * (1 - ax) * ay + im[y0c + 1, x0c + 1] * ax * ay)
    return v, ok


def carry(img: np.ndarray, mask: np.ndarray, pts: np.ndarray, ok: np.ndarray, centre: tuple[float, float], psi: float):
    """The overhead frame and its mask in the product view, with the overhead image centre at floor
    point `centre`, its image x axis at angle psi in the floor plan."""
    d = pts - np.asarray(centre)
    c, s = np.cos(psi), np.sin(psi)
    lx, ly = c * d[..., 0] + s * d[..., 1], -s * d[..., 0] + c * d[..., 1]
    uu = fr.W / 2 + F_UR * lx / H_UR
    vv = fr.H / 2 + F_UR * ly / H_UR
    val, inside = sample(img, uu, vv)
    m, _ = sample(mask.astype(np.float64), uu, vv)
    return val, ok & inside & (m >= 0.5)


def reproject(a) -> int:
    a.whole_floor = a.whole_floor or a.empty
    real = fr.RealSet(a.real)
    base = fr.SimSplit(a.base)
    fi, fm = fgmod.load(a.fg)
    masks = {int(i): m for i, m in zip(fi, fm)}
    labels = {int(x) for x in a.labels.split(",")}
    if a.empty:
        picks = [i for i in masks if not masks[i].any()]
    else:
        picks = [i for i in masks if real.rows[i]["label"] in labels and masks[i].any()]
    # Base frames: no person pixel, the robot docked or not, any furniture.
    bases = [j for j in range(len(base)) if not (np.asarray(base.seg[j]) == fr.SEG_PERSON).any()][: max(1, a.bases)]
    if not bases:
        raise SystemExit("no rendered frame without a person")
    pts, ok = product_rays()
    final = Path(a.out)
    if final.exists():
        raise SystemExit(f"{final} exists")
    out = final.with_name(final.name + ".part")
    out.mkdir(parents=True, exist_ok=False)
    rows, new_masks, notes = [], [], []
    with open(out / "frames.u8", "wb") as fo:
        for n, i in enumerate(picks):
            j = bases[n % len(bases)]
            bimg = np.asarray(base.images[j]).astype(np.float64)
            bseg = np.asarray(base.seg[j])
            grown = fgmod._dilate(masks[i])
            for _ in range(MASK_GROW - 1):
                grown = fgmod._dilate(grown)
            ur = np.asarray(real.images[i])
            ur_floor = float(np.median(ur[~fgmod._dilate(grown)]))
            done = False
            for centre in PLACEMENTS[: a.placements]:
                for psi in (0.0, np.pi / 2):
                    if a.whole_floor:
                        # The whole overhead frame, wherever it lands on the render's floor.
                        val, paste = carry(ur, np.ones_like(grown), pts, ok, centre, psi)
                        paste &= bseg == 0
                        if paste.sum() < 500 or (masks[i].any() and not (carry(ur, masks[i], pts, ok, centre, psi)[1] & paste).any()):
                            continue
                        floor_here = float(np.median(bimg[paste]))
                    else:
                        val, paste = carry(ur, grown, pts, ok, centre, psi)
                        if paste.sum() < 50 or (bseg[paste] == 0).mean() < 0.9:
                            continue
                        ring = fgmod._dilate(fgmod._dilate(paste)) & ~paste & (bseg == 0)
                        floor_here = float(np.median(bimg[ring])) if ring.any() else ur_floor
                    comp = np.where(paste, val * floor_here / max(ur_floor, 1.0), bimg)
                    _, person = carry(ur, masks[i], pts, ok, centre, psi)
                    fo.write(np.clip(np.rint(comp), 0, 255).astype(np.uint8).tobytes())
                    r = dict(real.rows[i])
                    r.update(probe_source=i, probe_base=j, probe_centre=list(centre), probe_psi=psi)
                    rows.append(r)
                    new_masks.append(person)
                    done = True
                    break
                if done:
                    break
            if not done:
                notes.append(i)
    (out / "index.jsonl").write_text("".join(json.dumps(r) + "\n" for r in rows))
    m = np.stack(new_masks) if new_masks else np.zeros((0, fr.H, fr.W), bool)
    np.savez_compressed(out / "fg.npz", index=np.arange(len(rows), dtype=np.int64), mask=np.packbits(m, axis=-1), shape=np.asarray(m.shape), background=np.asarray("reprojected"))
    carry_prepared(Path(a.real), out)
    (out / "probe.json").write_text(json.dumps({"real": str(Path(a.real).resolve()), "base": str(Path(a.base).resolve()), "frames": len(rows), "not_placed": notes, "F_UR": F_UR, "H_UR": H_UR}, indent=1) + "\n")
    out.rename(final)
    print(f"{final}: {len(rows)} frames carried into the product view ({len(notes)} not placed)")
    return 0


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    p = sub.add_parser("photo")
    p.add_argument("--src", type=Path, required=True)
    p.add_argument("--fg", type=Path)
    p.add_argument("--transforms", required=True)
    p.add_argument("--out", type=Path, required=True)
    p.add_argument("--sample", type=int, default=0)
    p.add_argument("--steps", type=int, default=0)
    p.add_argument("--seed", type=int, default=0)
    q = sub.add_parser("reproject")
    q.add_argument("--real", type=Path, required=True)
    q.add_argument("--fg", type=Path, required=True)
    q.add_argument("--base", type=Path, required=True)
    q.add_argument("--out", type=Path, required=True)
    q.add_argument("--labels", default="1")
    q.add_argument("--placements", type=int, default=len(PLACEMENTS))
    q.add_argument("--bases", type=int, default=40)
    q.add_argument("--whole-floor", action="store_true", help="paste the whole overhead frame on the render's floor, not only the person")
    q.add_argument("--empty", action="store_true", help="the steps with no one in view (whole floor implied)")
    a = ap.parse_args(argv)
    safe_out.check(a.out)
    return photo(a) if a.cmd == "photo" else reproject(a)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
