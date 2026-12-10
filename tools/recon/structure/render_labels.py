"""Render a room label image (16-bit PGM, 0 = no room, k = room k) or an
8-bit stage image as a PNG one can look at, optionally cropped and scaled.

    render_labels.py labels IN.pgm OUT.png [--map MAP.pgm] [--crop x0,y0,x1,y1] [--scale N]
    render_labels.py stages IN.pgm OUT.png [--crop ...] [--scale N]
    render_labels.py ascii  IN.pgm OUT.txt|- [--crop ...]

`labels`: each label gets a fixed colour (a hash of its number, so the same
number has the same colour in every image); unlabelled pixels are white where
MAP.pgm (if given) is free (>= 250) and black elsewhere.

`stages`: an 8-bit image with codes 0 obstacle, 255 free, 50 cut cell, 100
graph cell, 150 graph node, 200 critical point (the Voronoi step's debug
image); each code gets a colour, any other value stays grey.

numpy and Pillow (the recon venv's) only.
"""
from __future__ import annotations

import argparse
import sys
from pathlib import Path

import numpy as np
from PIL import Image

sys.path.insert(0, str(Path(__file__).resolve().parent))  # run with python -I, the script's directory is not on the path
import pnm  # noqa: E402

STAGE_COLOURS = {
    0: (0, 0, 0),
    255: (255, 255, 255),
    50: (230, 30, 30),
    100: (40, 90, 230),
    150: (250, 160, 0),
    200: (0, 170, 60),
}


def label_colour(k: int) -> tuple[int, int, int]:
    """A fixed, fairly saturated colour for label k > 0."""
    h = (k * 2654435761) & 0xFFFFFFFF
    r, g, b = (h >> 16) & 0xFF, (h >> 8) & 0xFF, h & 0xFF
    lo = min(r, g, b)
    # Keep it away from white and black so it reads against both.
    return (int(40 + (r - lo) * 0.7), int(40 + (g - lo) * 0.7), int(40 + (b - lo) * 0.7))


def labels_rgb(labels: np.ndarray, free: np.ndarray | None = None) -> np.ndarray:
    out = np.zeros(labels.shape + (3,), np.uint8)
    if free is not None:
        out[free] = 255
    for k in np.unique(labels):
        if k == 0:
            continue
        out[labels == k] = label_colour(int(k))
    return out


def stages_rgb(stages: np.ndarray) -> np.ndarray:
    out = np.full(stages.shape + (3,), 128, np.uint8)
    for code, c in STAGE_COLOURS.items():
        out[stages == code] = c
    return out


STAGE_CHARS = {0: "#", 255: ".", 50: "x", 100: "o", 150: "N", 200: "C"}


def stages_ascii(stages: np.ndarray, crop: tuple[int, int, int, int] | None) -> str:
    """A crop of a stage image as text, one character per pixel (STAGE_CHARS; '?' otherwise)."""
    if crop is not None:
        x0, y0, x1, y1 = crop
        stages = stages[y0:y1, x0:x1]
    return "\n".join("".join(STAGE_CHARS.get(int(v), "?") for v in row) for row in stages)


def crop_scale(rgb: np.ndarray, crop: tuple[int, int, int, int] | None, scale: int) -> np.ndarray:
    if crop is not None:
        x0, y0, x1, y1 = crop
        rgb = rgb[y0:y1, x0:x1]
    if scale > 1:
        rgb = rgb.repeat(scale, axis=0).repeat(scale, axis=1)
    return rgb


def parse_crop(s: str | None) -> tuple[int, int, int, int] | None:
    if s is None:
        return None
    v = [int(t) for t in s.split(",")]
    if len(v) != 4 or v[0] >= v[2] or v[1] >= v[3] or min(v) < 0:
        raise ValueError(f"--crop {s!r}: x0,y0,x1,y1 with x0 < x1, y0 < y1")
    return v[0], v[1], v[2], v[3]


def main(argv: list[str] | None = None) -> int:
    p = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    p.add_argument("kind", choices=["labels", "stages", "ascii"])
    p.add_argument("inp", type=Path)
    p.add_argument("out", type=Path, help="the PNG (ascii: '-' prints the text)")
    p.add_argument("--map", type=Path, help="the map PGM (labels only): free where >= 250")
    p.add_argument("--crop")
    p.add_argument("--scale", type=int, default=1)
    a = p.parse_args(argv)
    img = pnm.read(a.inp)
    if a.kind == "ascii":
        text = stages_ascii(img, parse_crop(a.crop))
        if str(a.out) == "-":
            print(text)
        else:
            a.out.write_text(text + "\n")
        return 0
    if a.kind == "labels":
        free = pnm.read(a.map) >= 250 if a.map else None
        if free is not None and free.shape != img.shape:
            raise SystemExit(f"map {free.shape} and labels {img.shape} differ in size")
        rgb = labels_rgb(img, free)
    else:
        rgb = stages_rgb(img)
    Image.fromarray(crop_scale(rgb, parse_crop(a.crop), max(1, a.scale))).save(a.out)
    print(f"{a.out}: {rgb.shape[1]} x {rgb.shape[0]} px")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
