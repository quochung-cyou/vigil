#!/usr/bin/env python3
"""Material values from measured spectra (NASA JPL ECOSTRESS spectral library).

For each spectrum in tools/scene/sources.json ("spectra"), from the pinned
file in $SCENE_CACHE/ecostress/ (tools/scene/fetch.py):

- nir850: the reflectance the ceiling camera sees under its LEDs, the
  spectrum weighted by the SFH 4715AS emission: a Gaussian at the 850 nm
  centroid with the datasheet's 30 nm FWHM (reference/datasheets/ams-osram/
  SFH-4715AS, "Centroid wavelength 850 nm", "Spectral bandwidth at 50%
  Irel,max (FWHM) 30 nm"). The samples' directional-hemispherical
  reflectance is the Lambertian albedo the renderer uses.
- emissivity: 1 − mean reflectance over 8–14 µm (Kirchhoff, for opaque
  samples), when the spectrum reaches 14 µm; None otherwise.

    python3 tools/scene/spectra.py           print the table (JSON)
    python3 tools/scene/spectra.py --check   self-test on synthetic spectra
"""

from __future__ import annotations

import json
import math
import os
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
LED_CENTROID_UM = 0.850
LED_FWHM_UM = 0.030
TIR_BAND_UM = (8.0, 14.0)


def read(path: Path) -> list[tuple[float, float]]:
    """(wavelength µm, reflectance 0..1), ascending; ECOSTRESS files give percent."""
    rows = []
    in_data = False
    for line in path.read_text(errors="replace").splitlines():
        parts = line.split()
        if len(parts) == 2:
            try:
                w, r = float(parts[0]), float(parts[1])
            except ValueError:
                continue
            in_data = True
            rows.append((w, r / 100.0))
        elif in_data and parts:
            break
    if len(rows) < 2:
        raise ValueError(f"{path}: no spectrum rows")
    return sorted(rows)


def interp(rows: list[tuple[float, float]], w: float) -> float | None:
    if w < rows[0][0] or w > rows[-1][0]:
        return None
    lo, hi = 0, len(rows) - 1
    while hi - lo > 1:
        mid = (lo + hi) // 2
        if rows[mid][0] <= w:
            lo = mid
        else:
            hi = mid
    (w0, r0), (w1, r1) = rows[lo], rows[hi]
    return r0 if w1 == w0 else r0 + (r1 - r0) * (w - w0) / (w1 - w0)


def led_weighted(rows: list[tuple[float, float]], centroid: float = LED_CENTROID_UM, fwhm: float = LED_FWHM_UM) -> float:
    """∫ R(λ) S(λ) dλ / ∫ S(λ) dλ for a Gaussian S, over ±3σ in 0.5 nm steps
    placed symmetrically about the centroid (so a linear R gives R(centroid))."""
    sigma = fwhm / (2.0 * math.sqrt(2.0 * math.log(2.0)))
    half = int(3 * sigma / 0.0005)
    num = den = 0.0
    for k in range(-half, half + 1):
        w = centroid + k * 0.0005
        r = interp(rows, w)
        if r is None:
            raise ValueError(f"spectrum does not cover {w:.4f} µm")
        s = math.exp(-0.5 * ((w - centroid) / sigma) ** 2)
        num += r * s
        den += s
    return num / den


def emissivity(rows: list[tuple[float, float]]) -> float | None:
    a, b = TIR_BAND_UM
    if rows[0][0] > a or rows[-1][0] < b:
        return None
    vals = [interp(rows, a + (b - a) * i / 600) for i in range(601)]
    return 1.0 - sum(vals) / len(vals)


def table(sources: dict, cache: Path) -> dict:
    out = {}
    for s in sources["spectra"]:
        rows = read(cache / "ecostress" / s["file"])
        e = emissivity(rows)
        out[s["id"]] = {
            "nir850": round(led_weighted(rows), 4),
            "emissivity": None if e is None else round(e, 3),
            "source": f"NASA JPL ECOSTRESS spectral library, {s['what']}: https://speclib.jpl.nasa.gov/ecospeclibdata/{s['file']}",
        }
    return out


def self_test() -> int:
    flat = [(0.4, 0.5), (15.0, 0.5)]
    assert abs(led_weighted(flat) - 0.5) < 1e-12
    ramp = [(0.4, 0.0), (1.3, 0.9)]  # R = λ − 0.4 (linear): the weighted mean is R at the centroid
    assert abs(led_weighted(ramp) - 0.45) < 1e-9, led_weighted(ramp)
    assert abs(emissivity([(0.4, 0.9), (15.0, 0.1)]) - (1 - (0.9 + (0.1 - 0.9) * ((11.0 - 0.4) / 14.6)))) < 1e-3
    assert emissivity([(0.4, 0.5), (12.5, 0.5)]) is None
    print("spectra: self-test OK")
    return 0


def main() -> int:
    if "--check" in sys.argv[1:]:
        return self_test()
    cache = Path(os.environ.get("SCENE_CACHE", Path.home() / ".cache" / "vigil-scene"))
    sources = json.loads((HERE / "sources.json").read_text())
    print(json.dumps(table(sources, cache), indent=1))
    return 0


if __name__ == "__main__":
    sys.exit(main())
