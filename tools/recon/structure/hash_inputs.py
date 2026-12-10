"""The sha256 of a scoring run's inputs, beside its output: the scorer's own files and every
per-scan input file, so a result names exactly what it read.

  python -I hash_inputs.py --scans-file FILE --template NAME=PATH_WITH_{scan} ... \\
          [--file NAME=PATH ...] [--output PATH ...] --out INPUTS.json

A per-scan file that does not exist is recorded as null (the scorer names it as left out).
"""
from __future__ import annotations

import argparse
import hashlib
import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import ipa_maps  # noqa: E402


def sha256(path: Path) -> str | None:
    p = Path(path)
    return hashlib.sha256(p.read_bytes()).hexdigest() if p.is_file() else None


def record(scans: list[str], templates: dict[str, str], files: dict[str, str], outputs: list[str]) -> dict:
    per_scan = {s: {k: sha256(Path(t.format(scan=s))) for k, t in templates.items()} for s in scans}
    missing = {k: sorted(s for s in scans if per_scan[s][k] is None) for k in templates}
    return {"files": {k: {"path": str(Path(p).resolve()), "sha256": sha256(Path(p))} for k, p in files.items()},
            "templates": templates, "scans": len(scans), "missing": missing, "per_scan": per_scan,
            "outputs": {str(Path(p).resolve()): sha256(Path(p)) for p in outputs}}


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--scans-file", required=True)
    ap.add_argument("--template", action="append", default=[], metavar="NAME=PATH", help="a per-scan input, with {scan}")
    ap.add_argument("--file", action="append", default=[], metavar="NAME=PATH", help="a single input (the scorer, a list)")
    ap.add_argument("--output", action="append", default=[], help="an output file of the run, hashed too")
    ap.add_argument("--out", required=True)
    a = ap.parse_args(argv)
    pairs = lambda xs: dict(x.split("=", 1) for x in xs)  # noqa: E731
    templates = pairs(a.template)
    if any("{scan}" not in t for t in templates.values()):
        raise SystemExit("every --template needs {scan}")
    rec = record(ipa_maps.names(a.scans_file), templates, {"scans_file": a.scans_file, **pairs(a.file)}, a.output)
    Path(a.out).write_text(json.dumps(rec, indent=1))
    print(json.dumps({"scans": rec["scans"], "missing": {k: len(v) for k, v in rec["missing"].items()}}))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
