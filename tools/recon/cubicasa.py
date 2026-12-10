"""CubiCasa5K floor plans as LiDAR-plane occupancy maps with room ground truth,
in the form of ipa_room_segmentation's test maps (Amendment 4 of
docs/results/recon_eval_preregistration.md).

    python -I tools/recon/cubicasa.py sample --zip cubicasa5k.zip --seed 20261115 --n 100 [--exclude IDS.txt]
    python -I tools/recon/cubicasa.py prepare --zip cubicasa5k.zip --ids IDS.txt --out DIR

CubiCasa5K (A. Kalervo et al., "CubiCasa5K: A Dataset and an Improved
Multi-Task Model for Floorplan Image Analysis", SCIA 2019; Zenodo
10.5281/zenodo.2613548) annotates each plan as an SVG (model.svg): Space
polygons with their room type ("Space Bedroom", "Space Bath" ...), Wall
polygons, and Door and Window polygons inside the walls. Each plan is read
from the zip (never extracted, never executed) and drawn at 0.05 m per pixel,
ipa's maps' resolution:

- the map: walls and windows occupied (0), the floor of every space but the
  outdoor ones and every door opening free (255), the rest unknown (128),
  as a robot's map leaves what it never saw; no furniture (ipa's plain plans);
- the ground truth: every space but the outdoor ones filled white (255), with
  its outline drawn black, so each room is one 8-connected white region, as
  ipa's _gt_segmentation images are read;
- the scale: CubiCasa's space labels give each space's size in metres
  ("3.72 m x 1.86 m", else feet and inches, 12'3" x 6'1", converted exactly); the plan's
  metres per SVG unit is the median, over its
  labelled spaces, of label size over polygon bounding-box size (the
  orientation that agrees better) [D]. A plan with no metric label is skipped
  and named;
- the first floor (the SVG's "Floor-1" group) only [D].
"""

from __future__ import annotations

import argparse
import json
import random
import re
import sys
import zipfile
from pathlib import Path
import xml.etree.ElementTree as ET

import numpy as np

RES_M = 0.05  # ipa's test maps
SVG = "{http://www.w3.org/2000/svg}"
MARGIN_PX = 10


def check_expat() -> None:
    """The XML parser must carry expat's entity-expansion limits (expat >= 2.4.1)."""
    import pyexpat

    v = tuple(int(x) for x in re.findall(r"\d+", pyexpat.EXPAT_VERSION)[:3])
    if v < (2, 4, 1):
        raise SystemExit(f"{pyexpat.EXPAT_VERSION}: too old to parse untrusted XML safely")


def parse_matrix(t: str | None) -> np.ndarray:
    M = np.eye(3)
    for a, b, c, d, e, f in re.findall(r"matrix\(([^,\s]+)[,\s]+([^,\s]+)[,\s]+([^,\s]+)[,\s]+([^,\s]+)[,\s]+([^,\s]+)[,\s]+([^,\s)]+)\)", t or ""):
        M = M @ np.array([[float(a), float(c), float(e)], [float(b), float(d), float(f)], [0, 0, 1]])
    return M


def polygon_points(el, M: np.ndarray) -> np.ndarray | None:
    """The first polygon directly under `el`, in plan units."""
    for child in el:
        if child.tag == SVG + "polygon":
            v = [float(x) for x in re.split(r"[\s,]+", child.get("points", "").strip()) if x]
            if len(v) >= 6:
                p = np.array(v[: len(v) // 2 * 2]).reshape(-1, 2)
                h = np.c_[p, np.ones(len(p))] @ (M @ parse_matrix(child.get("transform"))).T
                return h[:, :2]
    return None


METRIC = re.compile(r"([\d.]+)\s*m\s*x\s*([\d.]+)\s*m")
IMPERIAL = re.compile(r"(\d+)'\s*(\d+)\"\s*x\s*(\d+)'\s*(\d+)\"")
INCH_M = 0.0254  # exact


def size_label(texts: list[str]) -> tuple[float, float] | None:
    """A space's size in metres from its labels: the metric one, else the feet-and-inches one."""
    for t in texts:
        m = METRIC.search(t)
        if m:
            return float(m.group(1)), float(m.group(2))
    for t in texts:
        m = IMPERIAL.search(t)
        if m:
            a, b, c, d = (int(x) for x in m.groups())
            return (12 * a + b) * INCH_M, (12 * c + d) * INCH_M
    return None


def read_plan(svg: bytes) -> dict:
    """Spaces (type, polygon, metric label), walls, doors and windows of the first floor."""
    root = ET.fromstring(svg)
    out = {"spaces": [], "walls": [], "doors": [], "windows": []}
    floor = None
    for g in root.iter(SVG + "g"):
        if "Floor-1" in (g.get("class") or "").split():
            floor = g
            break
    if floor is None:
        return out

    def walk(el, M):
        M = M @ parse_matrix(el.get("transform"))
        cls = (el.get("class") or "").split()
        if cls:
            kind = cls[0]
            if kind == "Space":
                poly = polygon_points(el, M)
                label = size_label([t.text or "" for t in el.iter(SVG + "text")])
                if poly is not None:
                    out["spaces"].append({"type": " ".join(cls[1:]) or "Undefined", "poly": poly, "label": label})
            elif kind == "Wall":
                poly = polygon_points(el, M)
                if poly is not None:
                    out["walls"].append(poly)
            elif kind == "Door":
                poly = polygon_points(el, M)
                if poly is not None:
                    out["doors"].append(poly)
            elif kind == "Window":
                poly = polygon_points(el, M)
                if poly is not None:
                    out["windows"].append(poly)
        for child in el:
            walk(child, M)

    walk(floor, parse_matrix(None))
    return out


def scale_m_per_unit(spaces: list[dict]) -> float | None:
    ratios = []
    for s in spaces:
        if not s["label"]:
            continue
        w, h = np.ptp(s["poly"][:, 0]), np.ptp(s["poly"][:, 1])
        if w <= 0 or h <= 0:
            continue
        a, b = s["label"]
        same, swapped = (a / w, b / h), (b / w, a / h)
        pick = min((same, swapped), key=lambda r: abs(r[0] - r[1]) / max(r))
        ratios.append(float(np.mean(pick)))
    return float(np.median(ratios)) if ratios else None


def outdoor(s: dict) -> bool:
    return s["type"].split()[0] == "Outdoor"


def rasterise(plan: dict, m_per_unit: float, res_m: float = RES_M) -> tuple[np.ndarray, np.ndarray]:
    from PIL import Image, ImageDraw

    k = m_per_unit / res_m
    pts = [p for s in plan["spaces"] for p in s["poly"]] + [p for w in plan["walls"] for p in w]
    lo = np.min(pts, axis=0)
    hi = np.max(pts, axis=0)
    size = (int(np.ceil((hi[0] - lo[0]) * k)) + 2 * MARGIN_PX, int(np.ceil((hi[1] - lo[1]) * k)) + 2 * MARGIN_PX)
    px = lambda poly: [((x - lo[0]) * k + MARGIN_PX, (y - lo[1]) * k + MARGIN_PX) for x, y in poly]
    occ = Image.new("L", size, 128)
    gt = Image.new("L", size, 0)
    do, dg = ImageDraw.Draw(occ), ImageDraw.Draw(gt)
    rooms = [s for s in plan["spaces"] if not outdoor(s)]
    for s in rooms:
        do.polygon(px(s["poly"]), fill=255)
        dg.polygon(px(s["poly"]), fill=255, outline=0)
    for w in plan["walls"] + plan["windows"]:
        do.polygon(px(w), fill=0)
        dg.polygon(px(w), fill=0)
    for d in plan["doors"]:
        do.polygon(px(d), fill=255)
    return np.asarray(occ), np.asarray(gt)


def split_ids(z: zipfile.ZipFile, split: str) -> list[str]:
    return sorted(z.read(f"cubicasa5k/{split}.txt").decode().split())


def test_ids(z: zipfile.ZipFile) -> list[str]:
    return split_ids(z, "test")


def read_ids(path: Path) -> list[str]:
    return [l.strip() for l in path.read_text().splitlines() if l.strip()]


def draw(ids: list[str], seed: int, n: int, exclude=()) -> list[str]:
    """`random.Random(seed).sample(sorted(ids minus exclude), n)`, sorted: with nothing excluded, exactly
    the draws Amendments 4 and 6 list; an excluded id not in `ids` is an error (a wrong list, not a no-op)."""
    pool = set(ids)
    unknown = sorted(set(exclude) - pool)
    if unknown:
        raise SystemExit(f"--exclude names {len(unknown)} ids not in the split, e.g. {unknown[0]}")
    return sorted(random.Random(seed).sample(sorted(pool - set(exclude)), n))


def polygon_area(p: np.ndarray) -> float:
    """Shoelace area of a simple polygon, in its units squared."""
    x, y = p[:, 0], p[:, 1]
    return 0.5 * abs(float(np.dot(x, np.roll(y, -1)) - np.dot(y, np.roll(x, -1))))


def room_areas(z: zipfile.ZipFile, split: str) -> dict:
    """Every non-outdoor space's floor area, m², over a split's plans (first floor,
    the plan's scale as `prepare` takes it); plans without a size label are skipped."""
    areas, skipped = [], []
    for i in split_ids(z, split):
        plan = read_plan(z.read(f"cubicasa5k{i}model.svg"))
        scale = scale_m_per_unit(plan["spaces"])
        if scale is None:
            skipped.append(i)
            continue
        areas += [polygon_area(s["poly"]) * scale * scale for s in plan["spaces"] if not outdoor(s)]
    a = np.array(areas)
    pct = {str(q): float(np.percentile(a, q)) for q in (1, 5, 50, 95, 99)}
    return {"split": split, "plans": len(split_ids(z, split)), "plansSkipped": len(skipped), "rooms": int(len(a)), "percentilesM2": pct, "skippedIds": skipped}


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    s = sub.add_parser("sample")
    s.add_argument("--zip", type=Path, required=True)
    s.add_argument("--seed", type=int, required=True)
    s.add_argument("--n", type=int, required=True)
    s.add_argument("--split", choices=["train", "val", "test"], default="test")
    s.add_argument("--exclude", type=Path, help="ids (one per line) not to draw: a fresh sample disjoint from an earlier one (Amendment 9)")
    p = sub.add_parser("prepare")
    p.add_argument("--zip", type=Path, required=True)
    p.add_argument("--ids", type=Path, required=True)
    p.add_argument("--out", type=Path, required=True)
    p.add_argument("--res", type=float, default=RES_M, help="metres per pixel (default ipa's 0.05; Amendment 6's grid: the product's 0.04)")
    r = sub.add_parser("room-areas", help="room-area percentiles of a split (Amendment 6)")
    r.add_argument("--zip", type=Path, required=True)
    r.add_argument("--split", choices=["train", "val", "test"], required=True)
    a = ap.parse_args(argv)
    check_expat()
    z = zipfile.ZipFile(a.zip)
    if a.cmd == "room-areas":
        print(json.dumps(room_areas(z, a.split), indent=1, sort_keys=True))
        return 0
    if a.cmd == "sample":
        for i in draw(split_ids(z, a.split), a.seed, a.n, read_ids(a.exclude) if a.exclude else ()):
            print(i)
        return 0
    from PIL import Image

    if a.out.exists():
        ap.error(f"{a.out} exists")
    a.out.mkdir(parents=True)
    index = []
    for i in [l.strip() for l in a.ids.read_text().splitlines() if l.strip()]:
        name = i.strip("/").replace("/", "_")
        plan = read_plan(z.read(f"cubicasa5k{i}model.svg"))
        scale = scale_m_per_unit(plan["spaces"])
        rec = {"id": i, "name": name, "spaces": len(plan["spaces"]), "rooms": sum(not outdoor(s) for s in plan["spaces"]), "walls": len(plan["walls"]), "doors": len(plan["doors"]), "mPerUnit": scale}
        if scale is None or not plan["walls"]:
            rec["skipped"] = "no metric space label" if scale is None else "no walls"
        else:
            occ, gt = rasterise(plan, scale, a.res)
            Image.fromarray(occ).save(a.out / f"{name}.png")
            Image.fromarray(gt).save(a.out / f"{name}_gt_segmentation.png")
            rec["sizePx"] = list(occ.shape[::-1])
            rec["roomTypes"] = sorted({s["type"] for s in plan["spaces"] if not outdoor(s)})
        index.append(rec)
        print(name, rec["skipped"] if "skipped" in rec else f"{rec['rooms']} rooms, {rec['sizePx']} px", flush=True)
    (a.out / "index.json").write_text(json.dumps({"resolutionM": a.res, "source": str(a.zip), "plans": index}, indent=1) + "\n")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
