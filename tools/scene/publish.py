#!/usr/bin/env python3
"""Pack the built scene assets and write the one scene manifest.

Input: the build directory of tools/scene/build_assets.py (plain GLBs and
their build records), tools/scene/sources.json, tools/scene/materials.json
and the pinned inputs in $SCENE_CACHE (tools/scene/fetch.py).

Output, in assets/scene/:
- <id>.glb, packed once with the `scene` profile of tools/assets/pack_glb.py
  (meshopt, WebP textures): the only copy, read by the renderer, the ray
  sensors and the radar (code/crates/vigil-scene, through vigil-glb) and the
  website (three.js MeshoptDecoder). Assets above LOD_ABOVE triangles also
  get <id>_lod1.glb, simplified to about LOD_TRIANGLES, for distant views.
- manifest.json: per asset its source (URL, authors, licence, the sha256 of
  every input file), real dimensions, fit rule, parts and their physical
  materials, file sha256; per material its NIR 850 nm albedo, emissivity,
  ITU-R P.2040-4 radio properties and look, each with its source or a D
  (design value) and the reason.

    python3 tools/scene/publish.py --build DIR    pack and write the manifest
    python3 tools/scene/publish.py --check        exit 1 if a file, hash, part
                                                  or material value disagrees
"""

from __future__ import annotations

import argparse
import hashlib
import json
import math
import os
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(HERE))
sys.path.insert(0, str(ROOT / "tools" / "assets"))
import p2040  # noqa: E402
import pack_glb  # noqa: E402
import spectra  # noqa: E402

OUT = ROOT / "assets" / "scene"
FORMAT = "vigil-scene/1"
GENERATOR = "tools/scene/publish.py (tools/scene/build_scene.sh)"
LOD_ABOVE = 20000
LOD_TRIANGLES = 8000
FIT = {
    "rule": "Each layout item takes an asset of its kind, turned by the item's front (vigil-scene place) and scaled per axis so the asset's footprint (the bounding box of footprintParts, else the whole asset) and its height (the top of heightPart, else of the asset) equal the item's sizeM. fit = exact assets are never scaled and must match within toleranceM.",
    "minScale": 0.75,
    "maxScale": 4.0 / 3.0,
    "toleranceM": 0.001,
    "D": "a fitted model stays recognisably the product it was made from within a quarter to a third of its size per axis; items no catalogue asset fits within that are built parametrically",
}
FRAME = "canonical asset frame: x across, y front to back with the front at -y, z up, metres, footprint centred on the origin, floor at z = 0 (the bed: x along its length, head end at -x; the walker: x forward, away from its user). The GLB is glTF Y up: glTF (x, y, z) = canonical (x, z, -y)."


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for block in iter(lambda: f.read(1 << 20), b""):
            h.update(block)
    return h.hexdigest()


def cache_dir() -> Path:
    return Path(os.environ.get("SCENE_CACHE", Path.home() / ".cache" / "vigil-scene"))


def pinned() -> dict[str, str]:
    sums = {}
    for line in (HERE / "SHA256SUMS").read_text().splitlines():
        if line.strip():
            digest, rel = line.split(None, 1)
            sums[rel.strip()] = digest
    return sums


def glb_triangles(path: Path) -> int:
    js, _ = pack_glb.read_glb(path.read_bytes())
    acc = js.get("accessors", [])
    return sum(acc[p["indices"]]["count"] // 3 for m in js.get("meshes", []) for p in m["primitives"])


def glb_parts(path: Path) -> dict[str, list[str]]:
    """node name -> the glTF material names its mesh uses, from the GLB itself."""
    js, _ = pack_glb.read_glb(path.read_bytes())
    mats = js.get("materials", [])
    out = {}
    for n in js.get("nodes", []):
        if "mesh" in n:
            prims = js["meshes"][n["mesh"]]["primitives"]
            out[n.get("name", "")] = sorted({mats[p["material"]].get("name", "") for p in prims})
    return out


# ---------------------------------------------------------------- materials

def resolve_value(entry: dict | None, values: dict, key: str, sources: dict) -> dict | None:
    if entry is None:
        return None
    if "spectrum" in entry:
        sid = entry["spectrum"]
        v = values[sid][key]
        if v is None:
            raise SystemExit(f"spectrum {sid} has no {key} (it does not cover the band): give a value with its reason")
        out = {"value": v, "source": values[sid]["source"]}
    else:
        out = {"value": entry["value"]}
        if "source" in entry:
            out["source"] = entry["source"]
    if "D" in entry:
        out["D"] = entry["D"]
    if "source" not in out and "D" not in out:
        raise SystemExit(f"{key} {entry}: neither a source nor a D reason")
    return out


def resolve_radar(entry: dict, table: list[dict]) -> dict:
    if "p2040" in entry:
        rows = [r for r in table if r["class"].lower() == entry["p2040"].lower()]
        if not rows:
            raise SystemExit(f"no ITU-R P.2040-4 Table 3 class {entry['p2040']!r}")
        return {"p2040": [{k: r[k] for k in ("class", "a", "b", "c", "d", "rangeGHz")} for r in rows], "source": p2040.SOURCE}
    if "textile" in entry:
        return {"textile": entry["textile"]}
    if "unlisted" in entry:
        return {"unlisted": entry["unlisted"]}
    raise SystemExit(f"radar entry {entry}: expected p2040, textile or unlisted")


def materials(sources: dict, catalogue: list[dict], cache: Path) -> dict:
    values = spectra.table(sources, cache)
    table = p2040.rows(cache)
    out = {}
    for m in catalogue:
        out[m["id"]] = {
            "what": m["what"],
            "nir850": resolve_value(m["nir850"], values, "nir850", sources),
            "emissivity": resolve_value(m["emissivity"], values, "emissivity", sources),
            "radar": resolve_radar(m["radar"], table),
            "layerM": m["layerM"],
            "pbr": m["pbr"],
        }
    return out


# ---------------------------------------------------------------- assets

def asset_source(a: dict, cache: Path, sums: dict) -> dict:
    src = a["source"]
    if src["type"] == "polyhaven":
        pid = src["id"]
        info = json.loads((cache / "polyhaven" / pid / "info.json").read_text())
        inputs = {k: v for k, v in sums.items() if k.startswith(f"polyhaven/{pid}/")}
        return {
            "type": "polyhaven", "id": pid, "resolution": src["resolution"], "name": info["name"],
            "url": f"https://polyhaven.com/a/{pid}", "api": f"https://api.polyhaven.com/files/{pid}",
            "authors": sorted(info.get("authors", {})), "licence": "CC0-1.0", "licenceUrl": "https://polyhaven.com/license",
            "publishedDimensionsMm": [round(v, 1) for v in info["dimensions"]],
            "inputs": inputs,
        }
    out = {"type": "parametric", "builder": src["builder"], "code": "tools/scene/parametric.py",
           "licence": "the repository's own work", "params": {k: v for k, v in src.items() if k not in ("type", "builder")}}
    if "document" in src:
        out["document"] = {"path": src["document"], "sha256": sums[src["document"]],
                           "url": next(d["url"] for d in sources_json()["documents"] if d["path"] == src["document"])}
    if "spec" in src:
        out["spec"] = {"path": src["spec"], "sha256": sha256_file(ROOT / src["spec"])}
    return out


def sources_json() -> dict:
    return json.loads((HERE / "sources.json").read_text())


def check_dimensions(a: dict, rec: dict) -> None:
    """A Poly Haven model's measured size must be its published one (sorted
    axes, within the larger of 2 mm and 0.5%): the build kept real-world
    scale. Poly Haven measures its source scene, not the glTF export, so the
    two differ by a few millimetres on large models [D]."""
    if a["source"]["type"] != "polyhaven":
        return
    pid = a["source"]["id"]
    info = json.loads((cache_dir() / "polyhaven" / pid / "info.json").read_text())
    size = sorted((rec["max"][i] - rec["min"][i]) * 1000 for i in range(3))
    pub = sorted(info["dimensions"])
    if any(abs(s - p) > max(2.0, 0.005 * p) for s, p in zip(size, pub)):
        raise SystemExit(f"{a['id']}: built size {size} mm is not Poly Haven's published {pub} mm")


def file_entry(path: Path) -> dict:
    return {"file": path.name, "bytes": path.stat().st_size, "sha256": sha256_file(path), "triangles": glb_triangles(path)}


def publish(build: Path) -> dict:
    sources = sources_json()
    catalogue = json.loads((HERE / "materials.json").read_text())["materials"]
    cache, sums = cache_dir(), pinned()
    mats = materials(sources, catalogue, cache)
    OUT.mkdir(parents=True, exist_ok=True)
    assets = []
    for a in sources["assets"]:
        rec = json.loads((build / f"{a['id']}.json").read_text())
        check_dimensions(a, rec)
        for p in rec["parts"]:
            for gm, mid in p["materials"].items():
                if mid not in mats:
                    raise SystemExit(f"{a['id']}: part {p['node']} material {gm} -> {mid!r} is not in materials.json")
        dst = OUT / f"{a['id']}.glb"
        pack_glb.pack(build / f"{a['id']}.glb", dst, "scene")
        lods = []
        if rec["triangles"] > LOD_ABOVE:
            ratio = LOD_TRIANGLES / rec["triangles"]
            lod = OUT / f"{a['id']}_lod1.glb"
            pack_glb.pack(build / f"{a['id']}.glb", lod, "scene", ("-si", f"{ratio:.4f}"))
            lods.append({"lod": 1, **file_entry(lod), "simplify": round(ratio, 4)})
        assets.append({
            "id": a["id"], "kind": a["kind"], **file_entry(dst), "lods": lods,
            "source": asset_source(a, cache, sums),
            "realDimensionsM": [round(rec["max"][i] - rec["min"][i], 4) for i in range(3)],
            "fit": a.get("fit", "scale"),
            "footprintParts": a.get("footprintParts"),
            "heightPart": a.get("heightPart"),
            "scaleBounds": a.get("scaleBounds"),
            "parts": [{"node": p["node"], "materials": p["materials"], "triangles": p["triangles"],
                       "minM": p["min"], "maxM": p["max"]} for p in rec["parts"]],
            "notes": a.get("notes"),
        })
    manifest = {
        "format": FORMAT, "generator": GENERATOR, "frame": FRAME, "fit": FIT,
        "inputs": {f"tools/scene/{n}": sha256_file(HERE / n) for n in ("sources.json", "materials.json", "SHA256SUMS", "parametric.py")},
        "packedBy": f"gltfpack {pack_glb.GLTFPACK_VERSION} {' '.join(pack_glb.PROFILES['scene'])} (tools/assets/pack_glb.py)",
        "materials": mats,
        "assets": assets,
    }
    (OUT / "manifest.json").write_text(json.dumps(manifest, indent=1) + "\n")
    return manifest


# ---------------------------------------------------------------- check

def check() -> list[str]:
    problems = []
    path = OUT / "manifest.json"
    if not path.exists():
        return [f"no {path}: run tools/scene/build_scene.sh"]
    m = json.loads(path.read_text())
    if m.get("format") != FORMAT:
        problems.append(f"manifest format {m.get('format')!r}, expected {FORMAT}")
    for n, digest in m["inputs"].items():
        if sha256_file(ROOT / n) != digest:
            problems.append(f"{n} changed since the manifest was written: rebuild (tools/scene/build_scene.sh)")
    sources = sources_json()
    ids = [a["id"] for a in sources["assets"]]
    if [a["id"] for a in m["assets"]] != ids:
        problems.append(f"manifest assets {[a['id'] for a in m['assets']]} are not sources.json's {ids}")
    listed = set()
    for a in m["assets"]:
        # A parametric asset built from a generated spec (the walker's, the dock's) is stale once the spec changes.
        spec = a["source"].get("spec")
        if spec and (not (ROOT / spec["path"]).exists() or sha256_file(ROOT / spec["path"]) != spec["sha256"]):
            problems.append(f"{a['id']}: {spec['path']} changed since the asset was built: rebuild (tools/scene/build_scene.sh)")
        for f in [a, *a["lods"]]:
            p = OUT / f["file"]
            listed.add(f["file"])
            if not p.exists():
                problems.append(f"{f['file']}: missing")
                continue
            if sha256_file(p) != f["sha256"] or p.stat().st_size != f["bytes"]:
                problems.append(f"{f['file']}: sha256 or size differs from the manifest")
            js, _ = pack_glb.read_glb(p.read_bytes())
            if not pack_glb.is_packed(js):
                problems.append(f"{f['file']}: not packed")
        parts = glb_parts(OUT / a["file"]) if (OUT / a["file"]).exists() else {}
        want = {p["node"]: sorted(p["materials"]) for p in a["parts"]}
        if parts != want:
            problems.append(f"{a['file']}: nodes and materials {parts} are not the manifest's {want}")
        for p in a["parts"]:
            for gm, mid in p["materials"].items():
                if mid not in m["materials"]:
                    problems.append(f"{a['id']}: {p['node']} names material {mid!r}, not in the manifest")
        for key in ("footprintParts",):
            for n in a.get(key) or []:
                if n not in want:
                    problems.append(f"{a['id']}: {key} {n!r} is not a part")
        if a.get("heightPart") and a["heightPart"] not in want:
            problems.append(f"{a['id']}: heightPart {a['heightPart']!r} is not a part")
    extra = sorted(p.name for p in OUT.glob("*.glb") if p.name not in listed)
    if extra:
        problems.append(f"files in {OUT} the manifest does not list: {extra}")
    cache = cache_dir()
    if (cache / p2040.PDF).exists():
        catalogue = json.loads((HERE / "materials.json").read_text())["materials"]
        if materials(sources, catalogue, cache) != m["materials"]:
            problems.append("material values differ from the pinned spectra, ITU table and materials.json: rebuild")
    else:
        print(f"publish: {cache} has no pinned inputs; material values not recomputed (tools/scene/fetch.py)")
    return problems


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--build", type=Path, help="build_assets.py output directory")
    ap.add_argument("--check", action="store_true")
    a = ap.parse_args()
    if a.check:
        problems = check()
        for p in problems:
            print(f"publish: {p}")
        print(f"publish: {'OK' if not problems else f'{len(problems)} problem(s)'} ({OUT.relative_to(ROOT)})")
        return 1 if problems else 0
    if not a.build:
        ap.error("--build DIR or --check")
    m = publish(a.build)
    total = sum(x["bytes"] + sum(l["bytes"] for l in x["lods"]) for x in m["assets"])
    for x in m["assets"]:
        lod = "".join(f", lod1 {l['triangles']} triangles {l['bytes'] / 1e6:.2f} MB" for l in x["lods"])
        print(f"publish: {x['id']:16s} {x['triangles']:7d} triangles {x['bytes'] / 1e6:6.2f} MB{lod}")
    print(f"publish: {len(m['assets'])} assets, {len(m['materials'])} materials, {total / 1e6:.2f} MB in {OUT.relative_to(ROOT)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
