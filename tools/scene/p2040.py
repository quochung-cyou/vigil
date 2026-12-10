#!/usr/bin/env python3
"""ITU-R P.2040-4 Table 3 (building material electrical properties), read
from the pinned official PDF ($SCENE_CACHE/itu/R-REC-P.2040-4-202509.pdf,
tools/scene/fetch.py) with pdftotext, never copied by hand.

Each row gives eps' = a·f^b and sigma = c·f^d (S/m), f in GHz, over a
frequency range. `rows()` returns every row; `at(name, f_ghz)` picks the row
of that material class whose range covers f and evaluates it.

    python3 tools/scene/p2040.py            print Table 3 as JSON
    python3 tools/scene/p2040.py 60.5       and every class at 60.5 GHz
    python3 tools/scene/p2040.py --check    parse self-test on the pinned PDF
"""

from __future__ import annotations

import json
import os
import re
import subprocess
import sys
from pathlib import Path

PDF = "itu/R-REC-P.2040-4-202509.pdf"
SOURCE = "ITU-R P.2040-4 (09/2025), Table 3: https://www.itu.int/rec/R-REC-P.2040-4-202509-I/en"
NUM = r"[-−]?\d+(?:\.\d+)?(?:\s*×\s*10[-−]?\d+)?"
ROW = re.compile(rf"^\s*([A-Z][A-Za-z ()≈]+?)\s+({NUM})\s+({NUM})\s+({NUM})\s+({NUM})\s+(.+?)\s*$")


def number(s: str) -> float:
    s = s.replace("−", "-").replace(" ", "")
    if "×10" in s:
        m, e = s.split("×10")
        return float(m) * 10 ** float(e)
    return float(s)


def text(cache: Path) -> str:
    out = subprocess.run(["pdftotext", "-layout", str(cache / PDF), "-"], capture_output=True, text=True, check=True)
    return out.stdout


def rows(cache: Path) -> list[dict]:
    t = text(cache)
    start = t.index("TABLE 3")
    end = t.index("The frequency ranges given in Table 3")
    found = []
    for line in t[start:end].splitlines():
        m = ROW.match(line)
        if not m:
            continue
        name, a, b, c, d, rng = m.groups()
        name = name.strip()
        rng = rng.replace("only", "").strip()
        nums = [float(x) for x in re.findall(r"\d+(?:\.\d+)?", rng)]
        if len(nums) != 2:
            continue
        # "Metal ... 107" is 10^7 with its superscript lost by pdftotext.
        c_val = 1e7 if name == "Metal" and c in ("107", "10 7") else number(c)
        found.append({
            "class": name,
            "a": number(a), "b": number(b), "c": c_val, "d": number(d),
            "rangeGHz": nums,
        })
    return found


def at(table: list[dict], name: str, f_ghz: float) -> dict:
    for r in table:
        lo, hi = r["rangeGHz"]
        if r["class"].lower() == name.lower() and lo <= f_ghz <= hi:
            return {**r, "f_GHz": f_ghz, "epsR": r["a"] * f_ghz ** r["b"], "sigmaSm": r["c"] * f_ghz ** r["d"]}
    raise KeyError(f"no ITU-R P.2040-4 Table 3 row for {name!r} covering {f_ghz} GHz")


def cache_dir() -> Path:
    return Path(os.environ.get("SCENE_CACHE", Path.home() / ".cache" / "vigil-scene"))


def self_test() -> int:
    t = rows(cache_dir())
    # The four rows tools/radio/fdtd869.py already uses.
    for name, want in [("Concrete", (5.24, 0.0, 0.0462, 0.7822)), ("Plasterboard", (2.73, 0.0, 0.0085, 0.9395)),
                       ("Wood", (1.99, 0.0, 0.0047, 1.0718)), ("Glass", (6.31, 0.0, 0.0036, 1.3394))]:
        r = at(t, name, 10.0)
        assert (r["a"], r["b"], r["c"], r["d"]) == want, (name, r)
    assert at(t, "Metal", 60.0)["c"] == 1e7
    assert at(t, "Floorboard", 60.0)["a"] == 3.66
    assert len({r["class"] for r in t}) >= 15, sorted({r["class"] for r in t})
    print(f"p2040: self-test OK ({len(t)} rows)")
    return 0


def main() -> int:
    args = sys.argv[1:]
    if "--check" in args:
        return self_test()
    t = rows(cache_dir())
    out = {"source": SOURCE, "rows": t}
    if args:
        f = float(args[0])
        out["at"] = {r["class"]: at(t, r["class"], f) for r in t if r["rangeGHz"][0] <= f <= r["rangeGHz"][1]}
    print(json.dumps(out, indent=1))
    return 0


if __name__ == "__main__":
    sys.exit(main())
