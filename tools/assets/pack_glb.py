#!/usr/bin/env python3
"""Pack GLBs for the website and the simulator: one compressed file, read by both.

Every GLB the website serves and the simulator renders (people in
assets/humans, rooms and furniture in assets/scene) is packed once with
gltfpack 1.3 (meshoptimizer, https://github.com/zeux/meshoptimizer,
MIT licence), pinned below by the SHA-256 GitHub publishes for the release
asset. The packed file is the only copy: three.js decodes it with
MeshoptDecoder, the simulator with code/crates/vigil-glb (meshoptimizer 1.3
itself), so both read the same numbers.

Profiles (gltfpack options):
  human   -cc -kn -km -vtf -ar 16
                               meshopt with filters; named nodes and
                               materials kept; float texture coordinates;
                               16-bit animation rotations (the default 12
                               bits moved vertices up to 0.85 mm, 16 bits
                               cost 0.15% in bytes); textures (already WebP)
                               copied unchanged.
  scene   -cc -kn -km -vtf -tw -tq 8 -tl 1024
                               as human, and JPEG/PNG textures to WebP at
                               quality 8, at most 1024 px.

gltfpack drops mesh names and the names of skinned mesh nodes; both carry
meaning here (vigil-body and tools/humans/check_assets.py key a part's NIR
surface by its mesh name). They are restored from the source file through
each primitive's material, which -km keeps: every mesh must use materials no
other mesh uses, or packing fails.

    python3 tools/assets/pack_glb.py --profile human SRC.glb DST.glb
    python3 tools/assets/pack_glb.py --profile human --in-place a.glb b.glb ...
    python3 tools/assets/pack_glb.py --check a.glb ...    packed, names present
    python3 tools/assets/pack_glb.py --fetch               get the pinned gltfpack
"""

from __future__ import annotations

import argparse
import hashlib
import io
import json
import os
import shutil
import struct
import subprocess
import sys
import tempfile
import urllib.request
import zipfile
from pathlib import Path

GLTFPACK_VERSION = "1.3"
GLTFPACK_URL = "https://github.com/zeux/meshoptimizer/releases/download/v1.3/gltfpack-ubuntu.zip"
# SHA-256 of gltfpack-ubuntu.zip as published by GitHub for release v1.3, and of the binary in it.
GLTFPACK_ZIP_SHA256 = "0666d9dc40d60fe5b9a45f3fc24f8e6ca87112974bd5de9ca57152aa13d06017"
GLTFPACK_BIN_SHA256_FILE = Path(__file__).resolve().parent / "SHA256SUMS"

PROFILES = {
    "human": ["-cc", "-kn", "-km", "-vtf", "-ar", "16"],
    "scene": ["-cc", "-kn", "-km", "-vtf", "-tw", "-tq", "8", "-tl", "1024"],
}
MESHOPT = "EXT_meshopt_compression"


def gltfpack_path() -> Path:
    default = Path.home() / ".cache" / "vigil-scene" / f"gltfpack-{GLTFPACK_VERSION}" / "gltfpack"
    return Path(os.environ.get("GLTFPACK", default))


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def pinned_bin_sha256() -> str:
    for line in GLTFPACK_BIN_SHA256_FILE.read_text().splitlines():
        if line.strip().endswith(" gltfpack") and not line.startswith("#"):
            return line.split()[0]
    raise SystemExit(f"{GLTFPACK_BIN_SHA256_FILE}: no gltfpack line")


def fetch() -> Path:
    """Download the release zip, check GitHub's digest, unpack the binary."""
    dst = gltfpack_path()
    dst.parent.mkdir(parents=True, exist_ok=True)
    req = urllib.request.Request(GLTFPACK_URL, headers={"User-Agent": "vigil-pack-glb/1"})
    data = urllib.request.urlopen(req, timeout=120).read()
    if sha256(data) != GLTFPACK_ZIP_SHA256:
        raise SystemExit(f"gltfpack zip sha256 {sha256(data)} != published {GLTFPACK_ZIP_SHA256}")
    with zipfile.ZipFile(io.BytesIO(data)) as z:
        dst.write_bytes(z.read("gltfpack"))
    dst.chmod(0o755)
    return dst


def gltfpack() -> Path:
    p = gltfpack_path()
    if not p.exists():
        raise SystemExit(f"gltfpack not found at {p}: run tools/assets/pack_glb.py --fetch (or set GLTFPACK)")
    got = sha256(p.read_bytes())
    if got != pinned_bin_sha256():
        raise SystemExit(f"{p}: sha256 {got} is not the pinned gltfpack {GLTFPACK_VERSION} ({pinned_bin_sha256()})")
    return p


def read_glb(data: bytes) -> tuple[dict, bytes]:
    magic, version, length = struct.unpack_from("<4sII", data, 0)
    if magic != b"glTF" or version != 2:
        raise ValueError("not a glTF 2.0 binary")
    off, js, bin_ = 12, None, b""
    while off < length:
        clen, ctype = struct.unpack_from("<I4s", data, off)
        chunk = data[off + 8:off + 8 + clen]
        if ctype == b"JSON":
            js = json.loads(chunk.decode("utf-8"))
        elif ctype == b"BIN\x00":
            bin_ = chunk
        off += 8 + clen
    if js is None:
        raise ValueError("no JSON chunk")
    return js, bin_


def write_glb(js: dict, bin_: bytes) -> bytes:
    text = json.dumps(js, separators=(",", ":")).encode("utf-8")
    text += b" " * (-len(text) % 4)
    bin_ = bin_ + b"\0" * (-len(bin_) % 4)
    total = 12 + 8 + len(text) + (8 + len(bin_) if bin_ else 0)
    out = struct.pack("<4sII", b"glTF", 2, total) + struct.pack("<I4s", len(text), b"JSON") + text
    if bin_:
        out += struct.pack("<I4s", len(bin_), b"BIN\x00") + bin_
    return out


def is_packed(js: dict) -> bool:
    return MESHOPT in js.get("extensionsUsed", [])


def material_names(js: dict, mesh: dict) -> tuple:
    mats = js.get("materials", [])
    return tuple(sorted(mats[p["material"]].get("name", "") if "material" in p else "" for p in mesh.get("primitives", [])))


def restore_names(src: dict, out: dict) -> None:
    """Give packed meshes (and the nodes that draw them) their source names,
    matched through the materials their primitives use."""
    by_mats: dict[tuple, tuple[str | None, list[str]]] = {}
    for mi, m in enumerate(src.get("meshes", [])):
        key = material_names(src, m)
        if key in by_mats or "" in key:
            raise SystemExit(f"cannot restore names: source mesh {m.get('name')!r} shares materials {key} with another mesh or has an unnamed one")
        nodes = sorted(n.get("name", "") for n in src.get("nodes", []) if n.get("mesh") == mi)
        by_mats[key] = (m.get("name"), nodes)
    seen = set()
    for mi, m in enumerate(out.get("meshes", [])):
        key = material_names(out, m)
        if key not in by_mats:
            raise SystemExit(f"cannot restore names: packed mesh {mi} uses materials {key} found in no source mesh")
        if key in seen:
            raise SystemExit(f"cannot restore names: two packed meshes use materials {key}")
        seen.add(key)
        name, node_names = by_mats[key]
        if name is not None:
            m["name"] = name
        drawers = [n for n in out.get("nodes", []) if n.get("mesh") == mi]
        if len(drawers) == len(node_names) == 1 and node_names[0]:
            drawers[0]["name"] = node_names[0]
    if len(seen) != len(by_mats):
        raise SystemExit(f"cannot restore names: {len(by_mats)} source meshes, {len(seen)} packed")


def pack(src_path: Path, dst_path: Path, profile: str, extra: tuple[str, ...] = ()) -> dict:
    src_bytes = src_path.read_bytes()
    src_js, _ = read_glb(src_bytes)
    if is_packed(src_js):
        raise SystemExit(f"{src_path}: already packed (pack the build output, not a packed file)")
    with tempfile.TemporaryDirectory() as tmp:
        tmp_out = Path(tmp) / "packed.glb"
        args = [*PROFILES[profile], *extra]
        r = subprocess.run([str(gltfpack()), "-i", str(src_path), "-o", str(tmp_out), *args], capture_output=True, text=True)
        if r.returncode != 0:
            raise SystemExit(f"gltfpack failed on {src_path}:\n{r.stdout}{r.stderr}")
        js, bin_ = read_glb(tmp_out.read_bytes())
    restore_names(src_js, js)
    js.setdefault("asset", {})["extras"] = {"packedBy": f"gltfpack {GLTFPACK_VERSION} {' '.join(args)} (tools/assets/pack_glb.py)"}
    data = write_glb(js, bin_)
    dst_path.parent.mkdir(parents=True, exist_ok=True)
    tmp_dst = dst_path.with_suffix(".glb.part")
    tmp_dst.write_bytes(data)
    tmp_dst.replace(dst_path)
    return {"file": str(dst_path), "from": len(src_bytes), "to": len(data)}


def check(paths: list[Path]) -> list[str]:
    fails = []
    for p in paths:
        try:
            js, _ = read_glb(p.read_bytes())
        except (OSError, ValueError) as e:
            fails.append(f"{p}: {e}")
            continue
        if not is_packed(js):
            fails.append(f"{p}: not packed (no {MESHOPT}); run tools/assets/pack_glb.py")
        for i, m in enumerate(js.get("meshes", [])):
            if not m.get("name"):
                fails.append(f"{p}: mesh {i} has no name")
    return fails


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--profile", choices=sorted(PROFILES))
    ap.add_argument("--extra", default="", help="more gltfpack options after the profile's (recorded in the file), e.g. \"-vp 16\"")
    ap.add_argument("--in-place", action="store_true", help="pack each file over itself")
    ap.add_argument("--check", action="store_true", help="verify files are packed and named")
    ap.add_argument("--fetch", action="store_true", help="download the pinned gltfpack")
    ap.add_argument("files", nargs="*", type=Path)
    a = ap.parse_args()
    if a.fetch:
        print(f"gltfpack {GLTFPACK_VERSION}: {fetch()}")
        gltfpack()
        return 0
    if a.check:
        fails = check(a.files)
        for f in fails:
            print(f"pack_glb: {f}", file=sys.stderr)
        print(f"pack_glb: {len(a.files)} files, {len(fails)} problems")
        return 1 if fails else 0
    if not a.profile:
        ap.error("--profile is required to pack")
    jobs = [(f, f) for f in a.files] if a.in_place else [(a.files[0], a.files[1])] if len(a.files) == 2 else ap.error("give SRC DST, or --in-place FILES")
    before = after = 0
    for src, dst in jobs:
        r = pack(src, dst, a.profile, tuple(a.extra.split()))
        before, after = before + r["from"], after + r["to"]
        print(f"packed {dst}: {r['from']} -> {r['to']} bytes")
    print(f"pack_glb: {len(jobs)} files, {before} -> {after} bytes ({after / max(before, 1):.0%})")
    return 0


if __name__ == "__main__":
    sys.exit(main())
