"""Build every scene asset as a plain GLB in the canonical asset frame.

Run inside Blender (tools/scene/build_scene.sh does):

    blender -b --factory-startup -P tools/scene/build_assets.py -- \
        --repo . --cache ~/.cache/vigil-scene --out <dir> [--only id,id]

For each asset in tools/scene/sources.json:
- a Poly Haven model is imported from the pinned glTF (tools/scene/fetch.py),
  its node transforms applied, and moved so its footprint (the bounding box
  of `footprintParts`, else the whole model) is centred on the origin with
  the floor at z = 0. Poly Haven models face glTF +Z, which Blender imports
  as -Y: the canonical front, so no turn is needed. Real-world scale is
  kept (the models are made at it); `realDimensionsM` records it.
- a parametric model is built by tools/scene/parametric.py.

Writes <out>/<id>.glb (plain, textures as the source JPEGs: pack_glb.py
re-encodes them) and <out>/<id>.json, the build record: node names, glTF
material names, triangle counts and bounds, read by make_manifest.py.
"""

from __future__ import annotations

import argparse
import json
import math
import struct
import sys
from pathlib import Path

import bpy
from mathutils import Matrix, Vector

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import parametric  # noqa: E402

sys.path.insert(0, str(HERE.parent / "assets"))
import pack_glb  # noqa: E402


def reset() -> None:
    bpy.ops.wm.read_factory_settings(use_empty=True)


def meshes() -> list:
    return [o for o in bpy.context.scene.objects if o.type == "MESH"]


def import_polyhaven(cache: Path, src: dict) -> list:
    pid, res = src["id"], src["resolution"]
    bpy.ops.import_scene.gltf(filepath=str(cache / "polyhaven" / pid / res / f"{pid}_{res}.gltf"))
    objs = meshes()
    for o in objs:
        mw = o.matrix_world.copy()
        o.parent = None
        if o.data.users > 1:
            o.data = o.data.copy()
        o.data.transform(mw)
        o.matrix_world = Matrix.Identity(4)
    for o in [o for o in bpy.context.scene.objects if o.type != "MESH"]:
        bpy.data.objects.remove(o)
    return merge_by_material(objs)


def merge_by_material(objs: list) -> list:
    """One object per material, named after it: a packed mesh is matched to
    its source through its material (tools/assets/pack_glb.py), and nothing
    downstream needs the source's finer split (a sofa's seat and base)."""
    for o in objs:
        if len(o.data.materials) > 1:
            raise ValueError(f"{o.name}: more than one material on one object; split it in the source first")
    groups: dict[str, list] = {}
    for o in objs:
        groups.setdefault(o.data.materials[0].name, []).append(o)
    out = []
    for name, group in groups.items():
        if len(group) > 1:
            with bpy.context.temp_override(active_object=group[0], selected_editable_objects=group,
                                           selected_objects=group):
                bpy.ops.object.join()
        group[0].name = name
        group[0].data.name = name
        out.append(group[0])
    return out


def bounds(objs: list, names: list | None = None) -> tuple[list, list]:
    lo = [math.inf] * 3
    hi = [-math.inf] * 3
    for o in objs:
        if names and o.name not in names:
            continue
        for v in o.data.vertices:
            for i in range(3):
                lo[i] = min(lo[i], v.co[i])
                hi[i] = max(hi[i], v.co[i])
    if lo[0] == math.inf:
        raise ValueError(f"no vertices in {names}")
    return lo, hi


def centre(objs: list, footprint: list | None) -> None:
    flo, fhi = bounds(objs, footprint)
    lo, _ = bounds(objs)
    t = Vector((-(flo[0] + fhi[0]) / 2, -(flo[1] + fhi[1]) / 2, -lo[2]))
    for o in objs:
        o.data.transform(Matrix.Translation(t))


def triangles(o) -> int:
    return sum(len(p.vertices) - 2 for p in o.data.polygons)


def physics_of(asset: dict, gltf_material: str) -> str:
    if asset["source"]["type"] == "polyhaven":
        return asset["materials"][gltf_material]
    return parametric.physics_id(gltf_material)


def record(asset: dict, objs: list) -> dict:
    lo, hi = bounds(objs)
    parts = []
    for o in sorted(objs, key=lambda o: o.name):
        plo, phi = bounds([o])
        parts.append({
            "node": o.name,
            "materials": {m.name: physics_of(asset, m.name) for m in o.data.materials},
            "triangles": triangles(o),
            "min": [round(v, 6) for v in plo],
            "max": [round(v, 6) for v in phi],
        })
    return {
        "id": asset["id"],
        "frame": "Blender Z up (x across, y front to back with the front at -y); the GLB is glTF Y up: (x, z, -y)",
        "min": [round(v, 6) for v in lo],
        "max": [round(v, 6) for v in hi],
        "triangles": sum(p["triangles"] for p in parts),
        "parts": parts,
    }


def export(path: Path) -> None:
    bpy.ops.export_scene.gltf(
        filepath=str(path), export_format="GLB", use_selection=False, export_apply=True,
        export_yup=True, export_texcoords=True, export_normals=True, export_tangents=False,
        export_materials="EXPORT", export_image_format="AUTO", export_cameras=False, export_lights=False,
        export_animations=False, export_skins=False, export_morph=False, export_extras=False,
    )
    canonical_triangle_order(path)


def canonical_triangle_order(path: Path) -> None:
    """Rewrite every index list in a canonical order: each triangle's
    corners rotated to start at its lowest index (winding kept), then the
    triangles sorted. Blender's exporter emits the same triangles in a
    run-dependent order for some meshes (tools/assets/glb_diff.py shows it);
    the order means nothing downstream, so the build fixes it and is
    reproducible byte for byte."""
    js, bin_ = pack_glb.read_glb(path.read_bytes())
    data = bytearray(bin_)
    fmt = {5121: "B", 5123: "H", 5125: "I"}
    for mesh in js.get("meshes", []):
        for prim in mesh["primitives"]:
            if "indices" not in prim:
                continue
            acc = js["accessors"][prim["indices"]]
            view = js["bufferViews"][acc["bufferView"]]
            ct, n = acc["componentType"], acc["count"]
            size = struct.calcsize(fmt[ct])
            if view.get("byteStride", size) != size:
                raise ValueError(f"{path}: strided index list")
            start = view.get("byteOffset", 0) + acc.get("byteOffset", 0)
            flat = struct.unpack_from(f"<{n}{fmt[ct]}", data, start)
            tris = []
            for k in range(0, n, 3):
                t = flat[k:k + 3]
                r = t.index(min(t))
                tris.append(t[r:] + t[:r])
            tris.sort()
            struct.pack_into(f"<{n}{fmt[ct]}", data, start, *[i for t in tris for i in t])
    path.write_bytes(pack_glb.write_glb(js, bytes(data)))


def build(asset: dict, catalogue: dict, cache: Path, repo: Path, out: Path) -> dict:
    reset()
    src = asset["source"]
    if src["type"] == "polyhaven":
        objs = import_polyhaven(cache, src)
        centre(objs, asset.get("footprintParts"))
        for o in objs:
            for m in o.data.materials:
                if m is not None and m.name not in asset["materials"]:
                    raise ValueError(f"{asset['id']}: glTF material {m.name!r} has no physical material in sources.json")
    elif src["type"] == "parametric":
        objs = parametric.BUILDERS[src["builder"]](catalogue, src, {"repo": str(repo)})
        for o in objs:
            for m in o.data.materials:
                if parametric.physics_id(m.name) not in catalogue:
                    raise ValueError(f"{asset['id']}: material {m.name!r} is not in materials.json")
    else:
        raise ValueError(f"{asset['id']}: unknown source type {src['type']!r}")
    export(out / f"{asset['id']}.glb")
    rec = record(asset, objs)
    (out / f"{asset['id']}.json").write_text(json.dumps(rec, indent=1) + "\n")
    return rec


def main() -> int:
    argv = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
    ap = argparse.ArgumentParser()
    ap.add_argument("--repo", type=Path, required=True)
    ap.add_argument("--cache", type=Path, required=True)
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--only", default="")
    a = ap.parse_args(argv)
    sources = json.loads((a.repo / "tools/scene/sources.json").read_text())
    catalogue = {m["id"]: m for m in json.loads((a.repo / "tools/scene/materials.json").read_text())["materials"]}
    only = {s for s in a.only.split(",") if s}
    a.out.mkdir(parents=True, exist_ok=True)
    for asset in sources["assets"]:
        if only and asset["id"] not in only:
            continue
        rec = build(asset, catalogue, a.cache, a.repo, a.out)
        size = [round(rec["max"][i] - rec["min"][i], 4) for i in range(3)]
        print(f"build_assets: {asset['id']:16s} {rec['triangles']:7d} triangles, {size[0]:.3f} x {size[1]:.3f} x {size[2]:.3f} m")
    return 0


if __name__ == "__main__":
    sys.exit(main())
