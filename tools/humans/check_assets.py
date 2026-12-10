#!/usr/bin/env python3
"""
Validate assets/humans/ (no Blender needed):

  python3 tools/humans/check_assets.py assets/humans

For every character in manifest.json: every required LOD (lod0 close-up,
lod1 room, lod2 overview) has a file, and for each LOD file: the .glb
parses (glTF 2.0 binary), triangles within that LOD's budget, the file within
the size budget (LOD0), every mesh skinned to the shared skeleton (joint
names equal skeleton.json's bones), every required clip present, textures
WebP, the file packed (tools/humans/pack_outputs.py: meshopt, its size in the
manifest current); then that the listed previews exist and LICENSES.md has no missing
licence. Exits 1 and lists every failure otherwise.
"""
import json
import os
import struct
import sys


def read_glb(path):
    gltf, size, _bin = read_glb_full(path)
    return gltf, size


def read_glb_full(path):
    """(gltf json, file size, binary chunk) of a .glb."""
    with open(path, "rb") as fh:
        data = fh.read()
    magic, version, length = struct.unpack_from("<4sII", data, 0)
    if magic != b"glTF" or version != 2:
        raise ValueError(f"{path}: not a glTF 2.0 binary")
    off, chunks = 12, {}
    while off < length:
        clen, ctype = struct.unpack_from("<I4s", data, off)
        off += 8
        chunks[ctype] = data[off:off + clen]
        off += clen
    return json.loads(chunks[b"JSON"].decode("utf-8")), len(data), chunks.get(b"BIN\x00", b"")


def triangles(gltf):
    """Triangles drawn, counting each node that instances a mesh."""
    per_mesh = []
    for mesh in gltf.get("meshes", []):
        n = 0
        for prim in mesh.get("primitives", []):
            if prim.get("mode", 4) != 4:
                continue
            acc = prim["indices"] if "indices" in prim else prim["attributes"]["POSITION"]
            n += gltf["accessors"][acc]["count"] // 3
        per_mesh.append(n)
    return sum(per_mesh[node["mesh"]] for node in gltf.get("nodes", []) if "mesh" in node)


def joint_names(gltf):
    names = set()
    for skin in gltf.get("skins", []):
        names |= {gltf["nodes"][j].get("name", "") for j in skin["joints"]}
    return names


def unskinned_meshes(gltf):
    return [node.get("name", "?") for node in gltf.get("nodes", []) if "mesh" in node and "skin" not in node]


def clip_names(gltf):
    return [a.get("name", "") for a in gltf.get("animations", [])]


def image_types(gltf):
    return {img.get("mimeType", "?") for img in gltf.get("images", [])}


def check(out_dir):
    fails, rows = [], []
    manifest = json.load(open(os.path.join(out_dir, "manifest.json")))
    skeleton = json.load(open(os.path.join(out_dir, "skeleton.json")))
    bones = {b["name"] for b in skeleton["bones"]}
    budgets = manifest["budgets"]
    required = manifest["requiredClips"]
    if not manifest.get("characters"):
        fails.append("manifest lists no characters")
    for name, ch in manifest.get("characters", {}).items():
        for lod in manifest.get("requiredLods", []):
            if lod not in ch["files"]:
                fails.append(f"{name}: no {lod} file")
        for lod, entry in ch["files"].items():
            if lod not in budgets["triangles"]:
                fails.append(f"{name}/{lod}: no triangle budget for this LOD")
                continue
            path = os.path.join(out_dir, entry["file"])
            tag = f"{name}/{lod}"
            if not os.path.exists(path):
                fails.append(f"{tag}: missing {entry['file']}")
                continue
            gltf, size = read_glb(path)
            tris = triangles(gltf)
            rows.append((tag, tris, size, len(clip_names(gltf)), len(joint_names(gltf))))
            if tris > budgets["triangles"][lod]:
                fails.append(f"{tag}: {tris} triangles > {budgets['triangles'][lod]}")
            if lod == "lod0" and size > budgets["maxGlbBytes"]:
                fails.append(f"{tag}: {size} bytes > {budgets['maxGlbBytes']}")
            if joint_names(gltf) != bones:
                fails.append(f"{tag}: skin joints differ from skeleton.json "
                             f"(missing {sorted(bones - joint_names(gltf))[:5]}, extra {sorted(joint_names(gltf) - bones)[:5]})")
            if unskinned_meshes(gltf):
                fails.append(f"{tag}: meshes without a skin: {unskinned_meshes(gltf)}")
            missing = [c for c in required if c not in clip_names(gltf)]
            if missing:
                fails.append(f"{tag}: missing clips {missing}")
            if image_types(gltf) - {"image/webp"}:
                fails.append(f"{tag}: non-WebP textures {sorted(image_types(gltf) - {'image/webp'})}")
            # The body keeps its share: a heavy hair or garment must not crush it.
            surfaces = ch.get("surfaces", {})
            floor = budgets.get("skinFloorTriangles", {}).get(lod)
            if floor:
                for m in gltf.get("meshes", []):
                    if str(surfaces.get(m.get("name", ""), "")).startswith("skin_"):
                        t = sum(gltf["accessors"][p["indices"]]["count"] // 3 for p in m.get("primitives", []) if "indices" in p)
                        if t < floor:
                            fails.append(f"{tag}: body mesh {m.get('name')!r} has {t} triangles < {floor}")
            # Every mesh part needs the NIR surface the IR renderer draws it with (surfaces.py).
            for m in gltf.get("meshes", []):
                key = surfaces.get(m.get("name", ""))
                if key is None:
                    fails.append(f"{tag}: mesh {m.get('name')!r} has no surface (run tools/humans/surfaces.py)")
                elif key not in ch.get("nirAlbedo", {}):
                    fails.append(f"{tag}: mesh {m.get('name')!r} surface {key} is not in nirAlbedo")
        if ch.get("sex") not in ("female", "male"):
            fails.append(f"{name}: sex must be female or male (run tools/humans/surfaces.py)")
        for rel in ch.get("previews", []):
            if not os.path.exists(os.path.join(out_dir, rel)):
                fails.append(f"{name}: missing preview {rel}")
    lic = os.path.join(out_dir, "LICENSES.md")
    if not os.path.exists(lic):
        fails.append("LICENSES.md missing")
    elif "NOT FOUND" in open(lic).read():
        fails.append("LICENSES.md has assets whose licence was not found")
    return fails, rows


def packed_fails(out_dir):
    """Every listed file packed (the only copy, read by the site and by vigil-body), sizes current."""
    sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
    import pack_outputs
    from pathlib import Path
    return pack_outputs.check(Path(out_dir))


def webp_size(blob):
    """(width, height) of a WebP image from its RIFF header, or None."""
    if len(blob) < 30 or blob[:4] != b"RIFF" or blob[8:12] != b"WEBP":
        return None
    kind = blob[12:16]
    if kind == b"VP8X":
        return 1 + int.from_bytes(blob[24:27], "little"), 1 + int.from_bytes(blob[27:30], "little")
    if kind == b"VP8L":
        b = int.from_bytes(blob[21:25], "little")
        return 1 + (b & 0x3FFF), 1 + ((b >> 14) & 0x3FFF)
    if kind == b"VP8 ":
        return int.from_bytes(blob[26:28], "little") & 0x3FFF, int.from_bytes(blob[28:30], "little") & 0x3FFF
    return None


def breakdown(gltf, binary=b""):
    """Bytes of the binary chunk by use: each image (with its size), mesh vertex data, indices, animation."""
    views = gltf.get("bufferViews", [])
    acc = gltf.get("accessors", [])

    def view_bytes(i):
        return views[i].get("byteLength", 0) if i is not None and i < len(views) else 0

    out = {}
    for img in gltf.get("images", []):
        v = img.get("bufferView")
        dims = ""
        if v is not None and binary:
            off = views[v].get("byteOffset", 0)
            wh = webp_size(binary[off:off + 32])
            dims = f" {wh[0]}x{wh[1]}" if wh else ""
        out[f"image {img.get('name', '?')} ({img.get('mimeType', '?')}{dims})"] = view_bytes(v)
    seen = set()
    for mesh in gltf.get("meshes", []):
        for prim in mesh.get("primitives", []):
            for attr, a in prim.get("attributes", {}).items():
                if a not in seen:
                    seen.add(a)
                    out["vertex " + attr.split("_")[0]] = out.get("vertex " + attr.split("_")[0], 0) + view_bytes(acc[a].get("bufferView"))
            if "indices" in prim and prim["indices"] not in seen:
                seen.add(prim["indices"])
                out["indices"] = out.get("indices", 0) + view_bytes(acc[prim["indices"]].get("bufferView"))
    anim_views = set()
    for anim in gltf.get("animations", []):
        for s in anim.get("samplers", []):
            for a in (s["input"], s["output"]):
                anim_views.add(acc[a].get("bufferView"))
    out["animation"] = sum(view_bytes(v) for v in anim_views if v is not None)
    if binary:
        out["other (skin matrices, padding)"] = max(0, len(binary) - sum(out.values()))
    return dict(sorted(out.items(), key=lambda kv: -kv[1]))


def main(argv):
    if len(argv) > 2 and argv[1] == "--breakdown":
        gltf, size, binary = read_glb_full(argv[2])
        print(f"{argv[2]}: {size} bytes ({size - len(binary) - 28} JSON, {len(binary)} binary), {triangles(gltf)} triangles")
        for k, v in breakdown(gltf, binary).items():
            print(f"  {v:9d}  {k}")
        return 0
    out_dir = argv[1] if len(argv) > 1 else "assets/humans"
    fails, rows = check(out_dir)
    fails += packed_fails(out_dir)
    print(f"{'file':28s} {'tris':>7s} {'bytes':>9s} {'clips':>5s} {'joints':>6s}")
    for tag, tris, size, clips, joints in rows:
        print(f"{tag:28s} {tris:7d} {size:9d} {clips:5d} {joints:6d}")
    if fails:
        print("FAIL:\n  " + "\n  ".join(fails))
        return 1
    print("check: OK")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
