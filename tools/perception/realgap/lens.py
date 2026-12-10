"""Radial lens mappings that meet stated fields of view, for the renderer's lens spread (RV-A).

The Raspberry Pi Camera Module 3 Wide NoIR's product brief (Raspberry Pi Ltd,
June 2024, "Variants") states a focal length of 2.75 mm and fields of view of
102 degrees horizontal, 67 vertical and 120 diagonal. The renderer's lens
(vigil-optics camera.rs) is equidistant, r = f theta, with f set by the
horizontal field alone: it gives about 57 degrees vertical and 117 diagonal.

`fit_kb3` solves the one-coefficient Kannala-Brandt mapping r = f (theta + k theta^3)
(J. Kannala, S. S. Brandt, "A generic camera model and calibration method for
conventional, wide-angle, and fish-eye lenses", IEEE TPAMI 28(8), 2006) through
the stated horizontal and vertical fields, and reports the diagonal it implies
(about 111.5 degrees against the brief's 120).

`fit_kb5`, the two-coefficient mapping r = f (theta + k1 theta^3 + k2 theta^5), has
one coefficient more and meets all three figures. Its slope dr/dtheta rises and then
falls (an S-shaped mapping), which none of the standard projections has: perspective
f tan(theta) and stereographic 2f tan(theta/2) are convex throughout, equisolid
2f sin(theta/2) and orthographic f sin(theta) concave, equidistant straight.

The self-test shows that the equidistant and the one-coefficient mappings each miss
one of the three figures, and that the two-coefficient fit meets all three with that
S shape. RV-A draws between the renderer's mapping and `fit_kb3`'s [D]: the brief's
three rounded figures are all there is to fit, and an exact fit through them takes a
shape no standard lens projection has.

    python -I lens.py [--width 320 --height 180 --hfov 102 --vfov 67 --dfov 120]
"""

import argparse
import math
import sys


def fov_of(r_of_theta, half_px: float, theta_max: float = math.pi * 0.999) -> float:
    """Full field of view (degrees) at image half-size `half_px` for a mapping r(theta) rising on [0, theta_max]."""
    lo, hi = 0.0, theta_max
    for _ in range(200):
        mid = 0.5 * (lo + hi)
        if r_of_theta(mid) < half_px:
            lo = mid
        else:
            hi = mid
    return math.degrees(2 * 0.5 * (lo + hi))


def equidistant_f(width: int, hfov_deg: float) -> float:
    """vigil-perception calib.rs from_hfov: f = (width / 2) / (hfov / 2)."""
    return (width / 2) / math.radians(hfov_deg / 2)


def fit_kb3(width: int, height: int, hfov_deg: float, vfov_deg: float) -> tuple[float, float]:
    """(f, k) of r = f (theta + k theta^3) through the horizontal and vertical half-fields."""
    th, tv = math.radians(hfov_deg / 2), math.radians(vfov_deg / 2)
    rh, rv = width / 2, height / 2
    # rh / rv = (th + k th^3) / (tv + k tv^3)  =>  k = (rh tv - rv th) / (rv th^3 - rh tv^3)
    k = (rh * tv - rv * th) / (rv * th**3 - rh * tv**3)
    f = rh / (th + k * th**3)
    return f, k


def solve3(m: list[list[float]], y: list[float]) -> list[float]:
    """x with m x = y, 3 x 3, by elimination with partial pivoting."""
    a = [row[:] + [v] for row, v in zip(m, y)]
    for c in range(3):
        p = max(range(c, 3), key=lambda r: abs(a[r][c]))
        a[c], a[p] = a[p], a[c]
        for r in range(c + 1, 3):
            g = a[r][c] / a[c][c]
            a[r] = [x - g * z for x, z in zip(a[r], a[c])]
    x = [0.0, 0.0, 0.0]
    for r in (2, 1, 0):
        x[r] = (a[r][3] - sum(a[r][j] * x[j] for j in range(r + 1, 3))) / a[r][r]
    return x


def fit_kb5(width: int, height: int, hfov_deg: float, vfov_deg: float, dfov_deg: float) -> tuple[float, float, float]:
    """(f, k1, k2) of r = f (theta + k1 theta^3 + k2 theta^5) through the horizontal, vertical and diagonal half-fields."""
    pts = [(math.radians(hfov_deg / 2), width / 2), (math.radians(vfov_deg / 2), height / 2), (math.radians(dfov_deg / 2), math.hypot(width / 2, height / 2))]
    a, b, c = solve3([[t, t**3, t**5] for t, _ in pts], [r for _, r in pts])
    return a, b / a, c / a


def kb5_slope(f: float, k1: float, k2: float, theta: float) -> float:
    """dr/dtheta of the two-coefficient mapping, px per radian."""
    return f * (1 + 3 * k1 * theta**2 + 5 * k2 * theta**4)


def kb5_turn(k1: float, k2: float) -> float:
    """The angle where the two-coefficient mapping stops rising (its slope's first zero), else about pi."""
    if k2 >= 0:
        return math.pi * 0.999
    u = (-3 * k1 - math.sqrt(9 * k1 * k1 - 20 * k2)) / (10 * k2)
    return min(math.sqrt(u), math.pi * 0.999)


def report(width: int, height: int, hfov: float, vfov: float, dfov: float = 120.0) -> dict:
    half_d = math.hypot(width / 2, height / 2)
    fe = equidistant_f(width, hfov)
    f, k = fit_kb3(width, height, hfov, vfov)
    f5, k1, k2 = fit_kb5(width, height, hfov, vfov, dfov)
    kb = lambda t: f * (t + k * t**3)
    kb5 = lambda t: f5 * (t + k1 * t**3 + k2 * t**5)
    eq = lambda t: fe * t
    return {
        "equidistant": {"f_px": fe, "hfov": fov_of(eq, width / 2), "vfov": fov_of(eq, height / 2), "dfov": fov_of(eq, half_d)},
        "kb3": {"f_px": f, "k": k, "hfov": fov_of(kb, width / 2), "vfov": fov_of(kb, height / 2), "dfov": fov_of(kb, half_d)},
        "kb5": {"f_px": f5, "k1": k1, "k2": k2, **{n: fov_of(kb5, h, kb5_turn(k1, k2)) for n, h in (("hfov", width / 2), ("vfov", height / 2), ("dfov", half_d))}},
    }


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--width", type=int, default=320)
    ap.add_argument("--height", type=int, default=180)
    ap.add_argument("--hfov", type=float, default=102.0)
    ap.add_argument("--vfov", type=float, default=67.0)
    ap.add_argument("--dfov", type=float, default=120.0)
    a = ap.parse_args(argv)
    for name, d in report(a.width, a.height, a.hfov, a.vfov, a.dfov).items():
        print(name, ", ".join(f"{k} {v:.4f}" for k, v in d.items()))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
