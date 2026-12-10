"""Re-runs one product row with a given vigil_recon_eval binary and compares
its outputs byte for byte with the row on record: the check that ties rows
made by one build to the commit another build came from.

    python -I tools/recon/reproduce.py --bin BIN --row RUN_DIR --manifest MANIFEST.json --frames keyframes|all --out SCRATCH_DIR --record REPRODUCE.json

RUN_DIR is the recorded row (it holds ours_run.json and the outputs);
SCRATCH_DIR must not exist. The record names the binary (sha256), the row,
the step's host record (host.py), and per output file both sha256 and whether
they are the same; `identical` is true only if every output is. ours_run.json
itself is not compared (it holds timings and the commit), and neither is
anything the row does not hold.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import host  # noqa: E402

OUTPUTS = ("ours_mesh_3cm.ply", "ours_mesh_6cm.ply", "ours_occupancy.pgm", "ours_sitemap.json", "frames_used.json")


def sha256(path: Path) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        while chunk := f.read(1 << 20):
            h.update(chunk)
    return h.hexdigest()


def compare(row: Path, out: Path) -> dict:
    files = {}
    for name in OUTPUTS:
        a, b = row / name, out / name
        if not a.exists():
            continue
        files[name] = {"recorded": sha256(a), "reproduced": sha256(b) if b.exists() else None}
        files[name]["same"] = files[name]["recorded"] == files[name]["reproduced"]
    return files


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--bin", type=Path, required=True)
    ap.add_argument("--row", type=Path, required=True)
    ap.add_argument("--manifest", type=Path, required=True)
    ap.add_argument("--frames", choices=["keyframes", "all"], required=True)
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--record", type=Path, required=True)
    a = ap.parse_args(argv)
    if a.out.exists():
        raise SystemExit(f"{a.out} exists; give a new scratch directory")
    host.run_recorded([a.bin, "--manifest", a.manifest, "--out", a.out, "--frames", a.frames], a.out / "steps" / "product.json", HERE.parents[1])
    files = compare(a.row, a.out)
    rec = {"binary": str(a.bin), "binarySha256": sha256(a.bin), "row": str(a.row), "manifest": str(a.manifest), "frames": a.frames,
           "step": json.loads((a.out / "steps" / "product.json").read_text()), "files": files,
           "identical": bool(files) and all(f["same"] for f in files.values())}
    a.record.parent.mkdir(parents=True, exist_ok=True)
    a.record.write_text(json.dumps(rec, indent=1) + "\n")
    print(f"{a.row}: {'identical' if rec['identical'] else 'DIFFERS'} ({', '.join(n for n, f in files.items() if not f['same']) or 'all ' + str(len(files)) + ' outputs'})")
    return 0 if rec["identical"] else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
