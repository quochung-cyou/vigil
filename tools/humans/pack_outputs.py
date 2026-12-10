#!/usr/bin/env python3
"""Pack the built humans in place: the packed GLB is the only copy.

Run by tools/humans/build_humans.sh after the Blender export (and usable on
its own on an existing assets/humans/). Every GLB listed in manifest.json is
packed with the shared packer (tools/assets/pack_glb.py, profile "human":
gltfpack 1.3, meshopt with filters, quantized), then checked against the
build output it replaces with `vigil_body compare` (vigil-body reading the
packed file through vigil-glb, posing every clip): the worst skinned vertex
distance must stay within --tol. The default, 2 mm, is below what any
simulated sensor resolves on a person: the closest is the robot's D435, whose
temporal noise is <= 1% of distance (RealSense D400 datasheet Table 4-15,
D43x) at its 195 mm minimum range at 848x480 (Table 4-12), i.e. 2 mm. gltfpack
stores skin weights in 8 bits, which moves vertices by up to about 1.1 mm in
the deepest poses (measured); positions (14 bits) and rotations (16 bits)
contribute about 0.1 mm. The manifest's file sizes are updated and each file
records how it was packed and the measured distance.

    python3 tools/humans/pack_outputs.py [--dir assets/humans] [--tol 2e-3]
    python3 tools/humans/pack_outputs.py --check   every listed file packed, sizes current

vigil_body is code/target/release/vigil_body unless VIGIL_BODY is set
(cargo build --release -p vigil-body --bin vigil_body).
"""

from __future__ import annotations

import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "assets"))
import pack_glb  # noqa: E402  (the shared packer)

PROFILE = "human"


def vigil_body() -> Path:
    p = Path(os.environ.get("VIGIL_BODY", ROOT / "code" / "target" / "release" / "vigil_body"))
    if not p.exists():
        sys.exit(f"{p} not found: cargo build --release -p vigil-body --bin vigil_body (or set VIGIL_BODY)")
    return p


def listed(manifest: dict) -> list[tuple[str, str, dict]]:
    return [(name, lod, f) for name, ch in sorted(manifest["characters"].items()) for lod, f in sorted(ch["files"].items())]


def check(d: Path) -> list[str]:
    manifest = json.loads((d / "manifest.json").read_text())
    fails = []
    for name, lod, f in listed(manifest):
        path = d / f["file"]
        fails += pack_glb.check([path])
        if path.exists() and f.get("bytes") != path.stat().st_size:
            fails.append(f"{name} {lod}: manifest says {f.get('bytes')} bytes, {f['file']} has {path.stat().st_size}")
        if "pack" not in f:
            fails.append(f"{name} {lod}: no pack record (run tools/humans/pack_outputs.py)")
    return fails


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--dir", type=Path, default=ROOT / "assets" / "humans")
    ap.add_argument("--tol", type=float, default=2e-3, help="largest skinned vertex distance allowed, m (see above)")
    ap.add_argument("--check", action="store_true")
    a = ap.parse_args()
    if a.check:
        fails = check(a.dir)
        for f in fails:
            print(f"pack_outputs: {f}", file=sys.stderr)
        print(f"pack_outputs: {len(fails)} problems")
        return 1 if fails else 0
    mpath = a.dir / "manifest.json"
    manifest = json.loads(mpath.read_text())
    body = vigil_body()
    before = after = 0
    with tempfile.TemporaryDirectory() as tmp:
        for name, lod, f in listed(manifest):
            path = a.dir / f["file"]
            js, _ = pack_glb.read_glb(path.read_bytes())
            if pack_glb.is_packed(js):
                print(f"{f['file']}: already packed")
                continue
            build = Path(tmp) / f["file"]
            shutil.copyfile(path, build)
            r = pack_glb.pack(build, path, PROFILE)
            cmp = subprocess.run([str(body), "compare", str(build), str(path), "--tol", str(a.tol)], capture_output=True, text=True)
            out = (cmp.stdout + cmp.stderr).strip()
            if cmp.returncode != 0:
                shutil.copyfile(build, path)  # leave the build output as it was
                sys.exit(f"{f['file']}: packed copy differs from the build output, restored the original:\n{out}")
            m = re.search(r"worst vertex distance ([0-9.e+-]+) m", out)
            f["bytes"] = path.stat().st_size
            f["pack"] = {
                "tool": f"gltfpack {pack_glb.GLTFPACK_VERSION} {' '.join(pack_glb.PROFILES[PROFILE])}",
                "buildBytes": r["from"],
                "worstVertexM": float(m.group(1)) if m else None,
            }
            before, after = before + r["from"], after + r["to"]
            print(f"{f['file']}: {r['from']} -> {r['to']} bytes, worst vertex {f['pack']['worstVertexM']:.2e} m")
            # After every file, so a failure part-way leaves each packed file recorded.
            mpath.write_text(json.dumps(manifest, indent=1))  # as build_humans.py and surfaces.py write it
    print(f"pack_outputs: {before} -> {after} bytes")
    fails = check(a.dir)
    for x in fails:
        print(f"pack_outputs: {x}", file=sys.stderr)
    return 1 if fails else 0


if __name__ == "__main__":
    sys.exit(main())
