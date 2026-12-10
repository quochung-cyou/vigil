#!/usr/bin/env python3
"""Skin's albedo under the ceiling LEDs, from NIST's skin reflectance data.

Source: Cooksey CC, Allen DW, Tsai BK (2017) Reference Data Set of Human Skin
Reflectance. J Res Natl Inst Stand Technol 122:26,
https://doi.org/10.6028/jres.122.026; data https://doi.org/10.18434/M38597
(NIST MIDAS, comma-separated text): 100 subjects, the inside of the right
forearm, 8°/hemispherical reflectance factor, 250-2500 nm every 3 nm, three
scans per subject and their mean ("Average"). The directional-hemispherical
reflectance is the Lambertian albedo the renderer uses.

Per subject, from the "Average" spectrum:
- nir: the reflectance weighted by the SFH 4715AS emission spectrum
  (code/crates/vigil-optics/data/sfh4715as.json, the datasheet's own curve
  digitised by tools/optics/led_curves.py): what the ceiling camera sees;
- visible: the mean reflectance over 400-700 nm, how light the skin looks.

A character's skin is a stated statistic of this measured range, not a
label: `CHOICES` ranks the subjects by `visible` and takes the median `nir`
of the lightest or the darkest quintile (20 subjects). The output
(tools/optics/skin_nist.json) lists the whole range, each choice with the
subjects it rests on, and the data file's sha256.

    python3 tools/optics/skin_nist.py            fetch (pinned) and write the table
    python3 tools/optics/skin_nist.py --check    self-test; exit 1 if the table differs
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import statistics
import sys
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
OUT = Path(__file__).resolve().parent / "skin_nist.json"
LED = ROOT / "code/crates/vigil-optics/data/sfh4715as.json"
DATA_DOI = "https://doi.org/10.18434/M38597"
# Where the DOI resolves (NIST MIDAS storage).
DATA_URL = "https://s3.amazonaws.com/nist-midas/1832_Data_JResNIST_skinrefl%20v3.txt"
DATA_SHA256 = "ce9aac735d9d83b4b874b98d45f1ebda682cdc0e652f804efe00ab2fce0c25d9"
PAPER = "Cooksey CC, Allen DW, Tsai BK (2017) Reference Data Set of Human Skin Reflectance. J Res NIST 122:26, https://doi.org/10.6028/jres.122.026"
# The paper's §3.1.1: a 25 mm circle on the inside of the right forearm,
# chosen for little body hair and sun damage.
SITE = ("inside of the right forearm, a sun-protected site: exposed skin (face, hands) may run a little darker; "
        "no correction is applied, as no source gives one")
# The paper's §3.1.2: 8° incidence, hemispherical detection in a PTFE
# sphere; it describes no specular exclusion port.
GEOMETRY = ("8°/hemispherical (directional-hemispherical) reflectance factor: hemispherical detection collects the "
            "specular reflection too (no specular exclusion is described), so this is the total reflectance; a "
            "renderer with a separate specular lobe must take that lobe's hemispherical reflectance off it")
# The paper's Table 1, expanded (k = 2).
UNCERTAINTY = 0.0048
VISIBLE_NM = (400.0, 700.0)
QUINTILE = 20
# skin key -> which end of the visible ranking it takes.
CHOICES = {"skin_light": "lightest", "skin_dark": "darkest"}


def cache_path() -> Path:
    base = Path(os.environ.get("SCENE_CACHE", Path.home() / ".cache" / "vigil-scene"))
    return base / "nist" / "skinrefl_v3.txt"


def sha256(p: Path) -> str:
    return hashlib.sha256(p.read_bytes()).hexdigest()


def fetch(dest: Path) -> Path:
    """The pinned data file, downloaded once into the cache."""
    if not dest.exists():
        dest.parent.mkdir(parents=True, exist_ok=True)
        tmp = dest.with_suffix(".part")
        with urllib.request.urlopen(DATA_URL, timeout=60) as r:
            tmp.write_bytes(r.read())
        tmp.replace(dest)
    got = sha256(dest)
    if got != DATA_SHA256:
        raise SystemExit(f"{dest}: sha256 {got}, pinned {DATA_SHA256} (the NIST file changed; review before re-pinning)")
    return dest


def parse(text: str) -> dict[str, list[tuple[float, float]]]:
    """Subject name -> its "Average" spectrum [(nm, reflectance)]. The file
    has a row naming the subjects over their four columns (R1, R2, R3,
    Average) and a header row "Wavelength (nm)", then one row per
    wavelength."""
    rows = [line.split(",") for line in text.splitlines()]
    head = next(i for i, r in enumerate(rows) if r and r[0].strip().startswith("Wavelength"))
    names, cols = rows[head - 1], rows[head]
    subjects: dict[str, int] = {}
    current = None
    for j, c in enumerate(cols):
        if j < len(names) and names[j].strip():
            current = names[j].strip()
        if c.strip() == "Average" and current:
            subjects[current] = j
    out: dict[str, list[tuple[float, float]]] = {s: [] for s in subjects}
    for r in rows[head + 1:]:
        if not r or not r[0].strip():
            continue
        try:
            nm = float(r[0])
        except ValueError:
            continue
        for s, j in subjects.items():
            if j < len(r) and r[j].strip():
                out[s].append((nm, float(r[j])))
    if not out or any(len(v) < 2 for v in out.values()):
        raise ValueError("no subject spectra found")
    return out


def interp(spec: list[tuple[float, float]], nm: float) -> float:
    lo, hi = 0, len(spec) - 1
    if not spec[lo][0] <= nm <= spec[hi][0]:
        raise ValueError(f"{nm} nm outside {spec[lo][0]}-{spec[hi][0]} nm")
    while hi - lo > 1:
        mid = (lo + hi) // 2
        if spec[mid][0] <= nm:
            lo = mid
        else:
            hi = mid
    (x0, y0), (x1, y1) = spec[lo], spec[hi]
    return y0 if x1 == x0 else y0 + (y1 - y0) * (nm - x0) / (x1 - x0)


def led_spectrum() -> list[tuple[float, float]]:
    doc = json.loads(LED.read_text())
    return list(zip(doc["spectrum"]["nm"], doc["spectrum"]["iRel"]))


def weighted(spec, weights) -> float:
    """Σ w(λ) R(λ) / Σ w(λ) over the weight's samples."""
    num = sum(w * interp(spec, nm) for nm, w in weights)
    den = sum(w for _, w in weights)
    return num / den


def visible(spec) -> float:
    lo, hi = VISIBLE_NM
    v = [r for nm, r in spec if lo <= nm <= hi]
    return sum(v) / len(v)


def derive(text: str, sha: str) -> dict:
    led = led_spectrum()
    subjects = parse(text)
    table = sorted(
        ({"subject": s, "nir": round(weighted(sp, led), 4), "visible": round(visible(sp), 4)} for s, sp in subjects.items()),
        key=lambda t: t["visible"],
    )
    nir = sorted(t["nir"] for t in table)
    choices = {}
    for key, end in CHOICES.items():
        group = table[-QUINTILE:] if end == "lightest" else table[:QUINTILE]
        choices[key] = {
            "albedo": round(statistics.median(t["nir"] for t in group), 3),
            "rule": f"median LED-weighted reflectance of the {QUINTILE} subjects with the {end} skin (mean 400-700 nm reflectance), measured on the {SITE.split(',')[0]}",
            "subjects": [t["subject"] for t in group],
            "visibleRange": [min(t["visible"] for t in group), max(t["visible"] for t in group)],
        }
    return {
        "format": "vigil-skin-nist/1",
        "generator": "tools/optics/skin_nist.py",
        "source": {"paper": PAPER, "dataDoi": DATA_DOI, "url": DATA_URL, "sha256": sha, "site": SITE, "geometry": GEOMETRY,
                   "expandedUncertaintyK2": UNCERTAINTY,
                   "measurand": "8°/hemispherical reflectance factor, inside of the right forearm, mean of 3 scans"},
        "weighting": "SFH 4715AS relative spectral emission (code/crates/vigil-optics/data/sfh4715as.json)",
        "subjects": len(table),
        "nirRange": {"min": nir[0], "p10": nir[len(nir) // 10], "median": round(statistics.median(nir), 4),
                     "p90": nir[(9 * len(nir)) // 10], "max": nir[-1]},
        "choices": choices,
        "table": table,
    }


def self_test() -> None:
    led = [(840.0, 0.5), (850.0, 1.0), (860.0, 0.5)]
    flat = [(250.0, 0.6), (2500.0, 0.6)]
    assert abs(weighted(flat, led) - 0.6) < 1e-12
    ramp = [(800.0, 0.0), (900.0, 1.0)]
    assert abs(weighted(ramp, led) - 0.5) < 1e-12, "a symmetric weight reads a ramp at its centre"
    text = "\n".join([
        "Skin reflectance,,,,,,,,",
        ",Subject 1,,,,Subject 2,,,",
        "Wavelength (nm),R1,R2,R3,Average,R1,R2,R3,Average",
        "400,0.1,0.1,0.1,0.20,0.3,0.3,0.3,0.40",
        "700,0.1,0.1,0.1,0.30,0.3,0.3,0.3,0.50",
        "1000,0.1,0.1,0.1,0.60,0.3,0.3,0.3,0.70",
    ])
    p = parse(text)
    assert list(p) == ["Subject 1", "Subject 2"] and p["Subject 2"][1] == (700.0, 0.5), p
    assert abs(visible(p["Subject 1"]) - 0.25) < 1e-12
    assert abs(interp(p["Subject 1"], 850.0) - 0.45) < 1e-12


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--check", action="store_true")
    a = ap.parse_args()
    self_test()
    data = fetch(cache_path())
    out = derive(data.read_text(encoding="utf-8", errors="replace"), sha256(data))
    text = json.dumps(out, indent=1, ensure_ascii=False) + "\n"
    if a.check:
        if not OUT.exists() or OUT.read_text() != text:
            print(f"{OUT.relative_to(ROOT)} differs from the data; run tools/optics/skin_nist.py", file=sys.stderr)
            return 1
        print(f"skin_nist: OK ({out['subjects']} subjects; " + ", ".join(f"{k} {v['albedo']}" for k, v in out["choices"].items()) + ")")
        return 0
    OUT.write_text(text)
    print(f"wrote {OUT.relative_to(ROOT)}: " + ", ".join(f"{k} {v['albedo']}" for k, v in out["choices"].items()) + f"; range {out['nirRange']}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
