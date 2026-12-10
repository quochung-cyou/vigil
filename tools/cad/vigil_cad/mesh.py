"""
Triangle meshes of the solids (OpenCASCADE's own mesher, per face, with its
normals) and the device GLB: one node per part, named by the part id, its
geometry in the part's frame in metres with z up (the export's frame; the
website places each node from the assembly), one primitive per material, and
the glTF materials from the one palette.

The GLB is written here, byte for byte, so the output is reproducible and the
node names and frames are exactly the export's; gltfpack then compresses it.
"""
from __future__ import annotations

import json
import struct
from array import array

from OCP.BRep import BRep_Tool
from OCP.BRepMesh import BRepMesh_IncrementalMesh
from OCP.BRepTools import BRepTools
from OCP.TopAbs import TopAbs_FACE, TopAbs_REVERSED
from OCP.TopExp import TopExp_Explorer
from OCP.TopLoc import TopLoc_Location
from OCP.TopoDS import TopoDS

from .palette import PALETTE, rgb


class Mesh:
    """Positions (mm), normals and triangle indices of one or more solids."""

    def __init__(self) -> None:
        self.pos = array("f")
        self.nrm = array("f")
        self.idx = array("I")

    @property
    def vertices(self) -> int:
        return len(self.pos) // 3

    @property
    def triangles(self) -> int:
        return len(self.idx) // 3

    def add(self, shape, linear_mm: float, angular_rad: float) -> None:
        w = shape.wrapped
        BRepTools.Clean_s(w)  # mesh at exactly this tolerance, not a finer one left from an earlier export
        BRepMesh_IncrementalMesh(w, linear_mm, False, angular_rad, True)
        exp = TopExp_Explorer(w, TopAbs_FACE)
        while exp.More():
            face = TopoDS.Face(exp.Current())
            loc = TopLoc_Location()
            tri = BRep_Tool.Triangulation_s(face, loc)
            if tri is not None:
                if not tri.HasNormals():
                    tri.ComputeNormals()
                trsf = loc.Transformation()
                flip = face.Orientation() == TopAbs_REVERSED
                base = self.vertices
                for i in range(1, tri.NbNodes() + 1):
                    p = tri.Node(i).Transformed(trsf)
                    n = tri.Normal(i).Transformed(trsf)
                    s = -1.0 if flip else 1.0
                    self.pos.extend((p.X(), p.Y(), p.Z()))
                    self.nrm.extend((s * n.X(), s * n.Y(), s * n.Z()))
                for i in range(1, tri.NbTriangles() + 1):
                    a, b, c = tri.Triangle(i).Get()
                    if flip:
                        b, c = c, b
                    self.idx.extend((base + a - 1, base + b - 1, base + c - 1))
            exp.Next()

    def triangles_mm(self):
        """Triangles as (p0, p1, p2) tuples in mm (for the print checks)."""
        p = self.pos
        for t in range(self.triangles):
            i, j, k = self.idx[3 * t], self.idx[3 * t + 1], self.idx[3 * t + 2]
            yield (
                (p[3 * i], p[3 * i + 1], p[3 * i + 2]),
                (p[3 * j], p[3 * j + 1], p[3 * j + 2]),
                (p[3 * k], p[3 * k + 1], p[3 * k + 2]),
            )


def _pad(b: bytes, fill: bytes = b"\x00") -> bytes:
    return b + fill * ((4 - len(b) % 4) % 4)


def write_glb(path: str, device_id: str, parts: list[tuple[str, dict[str, Mesh], list[tuple[str, dict[str, Mesh]]]]]) -> dict:
    """
    One GLB for a device: a root node named by the device with a child per
    part (named by the part id, identity transform) carrying the part's body
    mesh, and under it a child node per feature that adds material, named
    "<part>.<feature>" (a chip, a connector, a lens: findable by name). Every
    mesh has a primitive per material key. Positions are written in metres.
    Returns {triangles, parts, materials}.
    """
    keys = sorted({k for _, by, feats in parts for k in [*by, *(k2 for _, fb in feats for k2 in fb)]})
    materials = []
    for k in keys:
        f = PALETTE[k]
        r, g, b = rgb(f.colour)
        m: dict = {
            "name": k,
            "pbrMetallicRoughness": {
                "baseColorFactor": [round(r, 6), round(g, 6), round(b, 6), f.opacity],
                "metallicFactor": f.metallic,
                "roughnessFactor": f.roughness,
            },
        }
        if f.opacity < 1.0:
            m["alphaMode"] = "BLEND"
            m["doubleSided"] = True
        if f.emissive:
            er, eg, eb = rgb(f.emissive)
            m["emissiveFactor"] = [round(er, 6), round(eg, 6), round(eb, 6)]
        materials.append(m)
    mat_index = {k: i for i, k in enumerate(keys)}

    blob = bytearray()
    views: list[dict] = []
    accessors: list[dict] = []

    def view(data: bytes, target: int) -> int:
        nonlocal blob
        off = len(blob)
        blob += _pad(data)
        views.append({"buffer": 0, "byteOffset": off, "byteLength": len(data), "target": target})
        return len(views) - 1

    meshes: list[dict] = []
    nodes: list[dict] = []
    tris = 0

    def mesh_of(name: str, by: dict[str, Mesh]) -> int | None:
        nonlocal tris
        prims = []
        for k in sorted(by):
            m = by[k]
            if m.triangles == 0:
                continue
            pos_m = array("f", (v / 1000.0 for v in m.pos))
            lo = [min(pos_m[i::3]) for i in range(3)]
            hi = [max(pos_m[i::3]) for i in range(3)]
            pv = view(pos_m.tobytes(), 34962)
            accessors.append({"bufferView": pv, "componentType": 5126, "count": m.vertices, "type": "VEC3", "min": lo, "max": hi})
            pa = len(accessors) - 1
            nv = view(m.nrm.tobytes(), 34962)
            accessors.append({"bufferView": nv, "componentType": 5126, "count": m.vertices, "type": "VEC3"})
            na = len(accessors) - 1
            iv = view(m.idx.tobytes(), 34963)
            accessors.append({"bufferView": iv, "componentType": 5125, "count": len(m.idx), "type": "SCALAR"})
            ia = len(accessors) - 1
            prims.append({"attributes": {"POSITION": pa, "NORMAL": na}, "indices": ia, "material": mat_index[k]})
            tris += m.triangles
        if not prims:
            return None
        meshes.append({"name": name, "primitives": prims})
        return len(meshes) - 1

    part_nodes = []
    for part_id, by, feats in parts:
        node: dict = {"name": part_id}
        body = mesh_of(part_id, by)
        if body is not None:
            node["mesh"] = body
        children = []
        for fid, fb in feats:
            fm = mesh_of(f"{part_id}.{fid}", fb)
            if fm is None:
                continue
            nodes.append({"name": f"{part_id}.{fid}", "mesh": fm})
            children.append(len(nodes) - 1)
        if children:
            node["children"] = children
        nodes.append(node)
        part_nodes.append(len(nodes) - 1)
    root = {"name": device_id, "children": part_nodes}
    nodes.append(root)
    gltf = {
        "asset": {"version": "2.0", "generator": "vigil tools/cad (build123d + OpenCASCADE mesher)"},
        "scene": 0,
        "scenes": [{"name": device_id, "nodes": [len(nodes) - 1]}],
        "nodes": nodes,
        "meshes": meshes,
        "materials": materials,
        "accessors": accessors,
        "bufferViews": views,
        "buffers": [{"byteLength": len(blob)}],
    }
    js = _pad(json.dumps(gltf, separators=(",", ":"), sort_keys=True).encode(), b" ")
    bin_ = _pad(bytes(blob))
    total = 12 + 8 + len(js) + 8 + len(bin_)
    with open(path, "wb") as fh:
        fh.write(struct.pack("<4sII", b"glTF", 2, total))
        fh.write(struct.pack("<I4s", len(js), b"JSON"))
        fh.write(js)
        fh.write(struct.pack("<I4s", len(bin_), b"BIN\x00"))
        fh.write(bin_)
    return {"triangles": tris, "parts": len(parts), "materials": keys}


def read_glb_json(path: str) -> dict:
    """The JSON chunk of a GLB (for checks)."""
    with open(path, "rb") as fh:
        data = fh.read()
    magic, version, _ = struct.unpack_from("<4sII", data, 0)
    if magic != b"glTF" or version != 2:
        raise ValueError(f"{path}: not a glTF 2.0 binary")
    clen, ctype = struct.unpack_from("<I4s", data, 12)
    if ctype != b"JSON":
        raise ValueError(f"{path}: first chunk is not JSON")
    return json.loads(data[20 : 20 + clen].decode())
