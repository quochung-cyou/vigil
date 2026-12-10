"""
What each character's mesh parts are made of, for the IR renderer.

Writes into assets/humans/manifest.json, for every character:
  characters.<name>.surfaces  glTF mesh name -> nirAlbedo key (skin_light, cotton_dyed, ...)
  characters.<name>.sex       "female" | "male" (the stature table vigil-body scales it by)
  characters.<name>.nirAlbedo surface key -> 850 nm reflectance (characters.NIR_ALBEDO)
from how tools/humans/characters.py dresses the character, reading the node and
mesh names of the built GLBs (no Blender). vigil-body loads the map
(rig::Surface::from_key), so characters.py is the one definition of every
part's surface; a part without an entry fails to load.

  python3 tools/humans/surfaces.py [--dir assets/humans]           write
  python3 tools/humans/surfaces.py --check [--dir assets/humans]   exit 1 if manifest.json is stale
  python3 tools/humans/surfaces.py --self-test                     no files
"""

import argparse
import json
import os
import struct
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import characters as C  # noqa: E402

GLB_MAGIC = 0x46546C67  # "glTF"
JSON_CHUNK = 0x4E4F534A  # "JSON"


def glb_json(data: bytes) -> dict:
    magic, version, _length = struct.unpack_from("<III", data, 0)
    if magic != GLB_MAGIC or version != 2:
        raise ValueError("not a glTF 2.0 binary")
    chunk_len, chunk_type = struct.unpack_from("<II", data, 12)
    if chunk_type != JSON_CHUNK:
        raise ValueError("first GLB chunk is not JSON")
    return json.loads(data[20:20 + chunk_len])


def mesh_nodes(gltf: dict):
    """(node name, mesh name) for every node that carries a mesh."""
    meshes = gltf.get("meshes", [])
    return [(n.get("name", ""), meshes[n["mesh"]].get("name", "")) for n in gltf.get("nodes", []) if "mesh" in n]


def kind_of(node: str, spec: dict) -> str:
    """The surface kind of a node named '<character>.<asset>' (build_humans.classify's rules)."""
    n = node.lower()
    hair = os.path.splitext(spec["hair"][0])[0].lower()
    if n.endswith(".body"):
        return "skin"
    if "eyebrow" in n:
        return "brows"
    if "eyelash" in n:
        return "lashes"
    if "low-poly" in n or "high-poly" in n:
        return "eyes"
    if hair in n:
        return "hair"
    for asset, _dye, surface, _layer in spec["clothes"]:
        if os.path.splitext(asset)[0].lower() in n:
            return surface
    raise ValueError(f"unclassified node {node!r}")


def nir_key(kind: str, spec: dict) -> str:
    key = {
        "skin": f"skin_{spec['skin_tone']}",
        "hair": f"hair_{spec['hair_tone']}",
        "brows": f"hair_{spec['hair_tone']}",
        "lashes": f"hair_{spec['hair_tone']}",
        "eyes": "eyes",
        "cotton": "cotton_dyed",
        "felt": "felt",
        "leather": "leather",
    }[kind]
    if key not in C.NIR_ALBEDO:
        raise ValueError(f"surface key {key} not in characters.NIR_ALBEDO")
    return key


def surfaces_for(name: str, gltfs) -> dict:
    """mesh name -> nirAlbedo key over all of a character's LOD files."""
    spec = C.CHARACTERS[name]
    out = {}
    for gltf in gltfs:
        for node, mesh in mesh_nodes(gltf):
            key = nir_key(kind_of(node, spec), spec)
            if out.get(mesh, key) != key:
                raise ValueError(f"{name}: mesh {mesh!r} is both {out[mesh]} and {key}")
            out[mesh] = key
    return dict(sorted(out.items()))


def expected(directory: str, manifest: dict) -> dict:
    result = {}
    for name, entry in manifest["characters"].items():
        if name not in C.CHARACTERS:
            raise ValueError(f"manifest character {name} is not in characters.py")
        gltfs = []
        for f in entry["files"].values():
            with open(os.path.join(directory, f["file"]), "rb") as fh:
                gltfs.append(glb_json(fh.read()))
        result[name] = entry_for(name, gltfs)
    return result


def entry_for(name: str, gltfs) -> dict:
    """The manifest fields this tool owns for one character. nirAlbedo is
    written here, not at the Blender stage, so a reflectance change costs a
    manifest rewrite, not a rebuild."""
    return {"surfaces": surfaces_for(name, gltfs), "sex": C.CHARACTERS[name]["sex"],
            "nirAlbedo": dict(C.NIR_ALBEDO)}


def stale(manifest: dict, want: dict) -> list:
    """Characters whose manifest fields differ from what this tool writes."""
    return [n for n, w in want.items()
            if {k: manifest["characters"][n].get(k) for k in w} != w]


def self_test() -> None:
    def glb(nodes):
        meshes = [{"name": m} for _n, m in nodes]
        js = json.dumps({"asset": {"version": "2.0"}, "meshes": meshes,
                         "nodes": [{"name": n, "mesh": i} for i, (n, _m) in enumerate(nodes)]}).encode()
        js += b" " * (-len(js) % 4)
        return struct.pack("<III", GLB_MAGIC, 2, 20 + len(js)) + struct.pack("<II", len(js), JSON_CHUNK) + js

    nodes = [("caregiver.body", "base"), ("caregiver.ponytail01", "ponytail01"),
             ("caregiver.namuhekam_male_polo_shirt", "Polo_t-shirt"), ("caregiver.shoes06", "shoes06"),
             ("caregiver.eyebrow006", "eyebrow006"), ("caregiver.low-poly", "low-poly")]
    s = surfaces_for("caregiver", [glb_json(glb(nodes))])
    assert s == {"Polo_t-shirt": "cotton_dyed", "base": "skin_dark", "eyebrow006": "hair_dark",
                 "low-poly": "eyes", "ponytail01": "hair_dark", "shoes06": "leather"}, s
    try:
        kind_of("caregiver.mystery_hat", C.CHARACTERS["caregiver"])
        raise AssertionError("an unknown part must not classify")
    except ValueError:
        pass
    for name, spec in C.CHARACTERS.items():
        assert spec["sex"] in ("female", "male"), name
        for k in ("skin", "hair"):
            nir_key(k, spec)
    e = entry_for("caregiver", [glb_json(glb(nodes))])
    assert e["nirAlbedo"] == C.NIR_ALBEDO and e["sex"] == "female", e
    m = {"characters": {"caregiver": dict(e)}}
    assert stale(m, {"caregiver": e}) == []
    m["characters"]["caregiver"]["nirAlbedo"] = {**C.NIR_ALBEDO, "skin_dark": 0.0}
    assert stale(m, {"caregiver": e}) == ["caregiver"], "a changed reflectance must read as stale"
    print("self-test: OK")


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--dir", default=os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "assets", "humans"))
    ap.add_argument("--check", action="store_true")
    ap.add_argument("--self-test", action="store_true")
    a = ap.parse_args()
    if a.self_test:
        self_test()
        return 0
    path = os.path.join(a.dir, "manifest.json")
    with open(path) as fh:
        manifest = json.load(fh)
    want = expected(a.dir, manifest)
    if a.check:
        old = stale(manifest, want)
        if old:
            print(f"surfaces: stale for {', '.join(old)} (run tools/humans/surfaces.py)", file=sys.stderr)
            return 1
        print(f"surfaces: OK ({len(want)} characters)")
        return 0
    for n, w in want.items():
        manifest["characters"][n].update(w)
    # Same layout build_humans.py writes.
    with open(path, "w") as fh:
        json.dump(manifest, fh, indent=1)
    print(f"surfaces: wrote {len(want)} characters to {path}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
