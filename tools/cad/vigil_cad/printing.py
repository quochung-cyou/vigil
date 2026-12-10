"""
Print checks for the parts we print (supply = made, process = print): does
the part fit the bed, are its walls printable, how much of it overhangs
beyond the unsupported angle, and in which orientation. The profile is a
design record [D] (a desktop FFF printer class), not a slicer file.

Method:
- bed: the part's bounding box in the chosen orientation against the bed,
  allowing a quarter turn about z; a part that does not fit is reported with
  the number of segments it would need (round parts: equal arcs whose chord
  fits the bed).
- wall: the part's wall dimension from the export against perimeters × nozzle.
- overhang: area of triangles facing down more steeply than the profile's
  angle from vertical, not lying on the bed, from the part's own mesh.
"""
from __future__ import annotations

import math
from dataclasses import dataclass

ROUND_MODELS = {"Shell", "Dome", "BumperBand", "LedRing", "Head", "Ballast"}


@dataclass(frozen=True)
class PrintProfile:
    name: str
    material: str
    nozzle_mm: float
    layer_mm: float
    perimeters: int
    infill: str
    max_overhang_deg: float
    bed_mm: tuple[float, float, float]
    note: str

    @property
    def min_wall_mm(self) -> float:
        return self.nozzle_mm * self.perimeters


LAYER_MM = 0.2  # [D] every profile's layer height


def bed_from_export(export: dict) -> tuple[float, float, float]:
    """The usable bed (mm): the printer's bed from the export (vigil-hw print.rs, the one bed)
    less its edge margin on each side. An export without it is refused, never defaulted."""
    bed = export.get("printBedM")
    margin = export.get("printBedMarginM")
    if not bed or len(bed) != 3 or margin is None:
        raise ValueError("assembly.json has no printBedM / printBedMarginM: regenerate it with vigil_robot_files")
    return (bed[0] * 1000.0 - 2000.0 * margin, bed[1] * 1000.0 - 2000.0 * margin, bed[2] * 1000.0)


def profiles(bed: tuple[float, float, float]) -> dict[str, PrintProfile]:
    """The print profiles on `bed` (mm, usable)."""
    return {
        "ASA": PrintProfile("ASA structural", "ASA", 0.4, LAYER_MM, 3, "20 % gyroid", 45.0, bed,
                            "shell, skirt, dome, head and enclosures [D]: UV-stable, 3 perimeters (1.2 mm); "
                            "chamber 60-80 °C per QIDI's ASA TDS"),
        "TPU 95A": PrintProfile("TPU bumper", "TPU 95A", 0.4, LAYER_MM, 3, "15 % gyroid", 45.0, bed,
                                "bumper band [D]: flexible so the band can travel onto its safety edges"),
        "PC diffuser over an LED strip": PrintProfile("PC diffuser", "PC (clear)", 0.4, LAYER_MM, 2, "100 % (clear)", 45.0, bed,
                                                      "light-ring diffuser [D]: solid clear PC for even light"),
    }


def _bbox(tris) -> tuple[list[float], list[float]]:
    lo = [math.inf] * 3
    hi = [-math.inf] * 3
    for t in tris:
        for p in t:
            for i in range(3):
                lo[i] = min(lo[i], p[i])
                hi[i] = max(hi[i], p[i])
    return lo, hi


def _flip(t):
    """The triangle turned 180° about x (printed upside down), winding kept outward."""
    return tuple((p[0], -p[1], -p[2]) for p in t)


def overhang(tris, max_deg: float) -> tuple[float, float]:
    """(overhanging area mm², total area mm²) of triangles in print orientation (z up)."""
    lo, _ = _bbox(tris)
    limit = -math.sin(math.radians(max_deg))
    over = total = 0.0
    for a, b, c in tris:
        ux, uy, uz = b[0] - a[0], b[1] - a[1], b[2] - a[2]
        vx, vy, vz = c[0] - a[0], c[1] - a[1], c[2] - a[2]
        nx, ny, nz = uy * vz - uz * vy, uz * vx - ux * vz, ux * vy - uy * vx
        n = math.sqrt(nx * nx + ny * ny + nz * nz)
        if n == 0:
            continue
        area = n / 2
        total += area
        on_bed = max(a[2], b[2], c[2]) - lo[2] < 0.05
        if nz / n < limit and not on_bed:
            over += area
    return over, total


def segments_needed(model: str, size_mm: tuple[float, float, float], bed: tuple[float, float, float]) -> int:
    x, y, _ = size_mm
    if model in ROUND_MODELS:
        r = max(x, y) / 2
        half = math.asin(min(1.0, min(bed[0], bed[1]) / (2 * r)))
        return max(1, math.ceil(math.pi / half))
    return max(1, math.ceil(x / bed[0])) * max(1, math.ceil(y / bed[1]))


def check(part: dict, tris: list, wall_mm: float | None, profile: PrintProfile) -> dict:
    """Print check of one part from its mesh (mm, part frame, z up as modelled)."""
    best = None
    for name, ts in (("as modelled", tris), ("upside down", [_flip(t) for t in tris])):
        lo, hi = _bbox(ts)
        size = (hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2])
        fits = size[2] <= profile.bed_mm[2] and (
            (size[0] <= profile.bed_mm[0] and size[1] <= profile.bed_mm[1])
            or (size[1] <= profile.bed_mm[0] and size[0] <= profile.bed_mm[1])
        )
        over, total = overhang(ts, profile.max_overhang_deg)
        cand = (not fits, over, name, size, fits, total)
        if best is None or cand[:2] < best[:2]:
            best = cand
    assert best is not None
    _, over, orient, size, fits, total = best
    wall_ok = wall_mm is None or wall_mm >= profile.min_wall_mm
    segs = 1 if fits else segments_needed(part["model"], size, profile.bed_mm)
    supports = over > 25.0  # [D] above ~25 mm² a slicer adds supports rather than bridging
    return {
        "profile": profile.name,
        "orientation": orient,
        "bboxMm": [round(v, 2) for v in size],
        "fitsBed": fits,
        "segments": segs,
        "wallMm": wall_mm,
        "wallOk": wall_ok,
        "overhangMm2": round(over, 1),
        "overhangPct": round(100 * over / total, 2) if total else 0.0,
        "supports": supports,
        "ok": fits and wall_ok,
    }
