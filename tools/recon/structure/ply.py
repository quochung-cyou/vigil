"""Binary little-endian PLY meshes with per-face properties (Replica v1.0's habitat/mesh_semantic.ply
carries each face's `object_id`), read with numpy only.

PLY (P. Bourke's description, paulbourke.net/dataformats/ply/): an ASCII header ("ply",
"format binary_little_endian 1.0", "element <name> <count>", "property <type> <name>" or
"property list <count type> <item type> <name>", "end_header"), then each element's records in
order. Faces are read fast when every face has the same vertex count (Replica's are quads), else
one by one.
"""
from __future__ import annotations

from pathlib import Path

import numpy as np

TYPES = {
    "char": "i1", "int8": "i1", "uchar": "u1", "uint8": "u1", "short": "<i2", "int16": "<i2",
    "ushort": "<u2", "uint16": "<u2", "int": "<i4", "int32": "<i4", "uint": "<u4", "uint32": "<u4",
    "float": "<f4", "float32": "<f4", "double": "<f8", "float64": "<f8",
}


def parse_header(buf: bytes) -> tuple[list[dict], int]:
    end = buf.find(b"end_header")
    if not buf.startswith(b"ply") or end < 0:
        raise ValueError("not a PLY file")
    nl = buf.find(b"\n", end)
    body = nl + 1
    elements, fmt = [], None
    for line in buf[:end].decode("ascii", "replace").splitlines():
        t = line.split()
        if not t or t[0] in ("ply", "comment", "obj_info"):
            continue
        if t[0] == "format":
            fmt = t[1]
        elif t[0] == "element":
            elements.append({"name": t[1], "count": int(t[2]), "props": []})
        elif t[0] == "property":
            if t[1] == "list":
                elements[-1]["props"].append({"name": t[4], "list": (TYPES[t[2]], TYPES[t[3]])})
            else:
                elements[-1]["props"].append({"name": t[2], "type": TYPES[t[1]]})
    if fmt != "binary_little_endian":
        raise ValueError(f"PLY format {fmt!r}: only binary_little_endian is read here")
    return elements, body


def _read_element(buf: bytes, off: int, el: dict) -> tuple[dict, int]:
    props = el["props"]
    if not any("list" in p for p in props):
        dt = np.dtype([(p["name"], p["type"]) for p in props])
        a = np.frombuffer(buf, dtype=dt, count=el["count"], offset=off)
        return {p["name"]: a[p["name"]] for p in props}, off + dt.itemsize * el["count"]
    # A list property: try a constant count (one structured dtype), else record by record.
    first = {}
    o = off
    for p in props:
        if "list" in p:
            ct, it = p["list"]
            n = int(np.frombuffer(buf, dtype=ct, count=1, offset=o)[0])
            first[p["name"]] = n
            o += np.dtype(ct).itemsize + n * np.dtype(it).itemsize
        else:
            o += np.dtype(p["type"]).itemsize
    fields = []
    for p in props:
        if "list" in p:
            ct, it = p["list"]
            fields += [(p["name"] + "__n", ct), (p["name"], it, (first[p["name"]],))]
        else:
            fields.append((p["name"], p["type"]))
    dt = np.dtype(fields)
    if off + dt.itemsize * el["count"] <= len(buf):
        a = np.frombuffer(buf, dtype=dt, count=el["count"], offset=off)
        if all(np.all(a[p["name"] + "__n"] == first[p["name"]]) for p in props if "list" in p):
            return {p["name"]: a[p["name"]] for p in props}, off + dt.itemsize * el["count"]
    out = {p["name"]: [] for p in props}
    o = off
    for _ in range(el["count"]):
        for p in props:
            if "list" in p:
                ct, it = p["list"]
                n = int(np.frombuffer(buf, dtype=ct, count=1, offset=o)[0])
                o += np.dtype(ct).itemsize
                out[p["name"]].append(np.frombuffer(buf, dtype=it, count=n, offset=o))
                o += n * np.dtype(it).itemsize
            else:
                out[p["name"]].append(np.frombuffer(buf, dtype=p["type"], count=1, offset=o)[0])
                o += np.dtype(p["type"]).itemsize
    return {k: (v if any("list" in p and p["name"] == k for p in props) else np.array(v)) for k, v in out.items()}, o


def read(path: str | Path) -> dict:
    """{element name: {property name: array (a list of arrays for a variable-length list)}}."""
    buf = Path(path).read_bytes()
    elements, off = parse_header(buf)
    out = {}
    for el in elements:
        out[el["name"]], off = _read_element(buf, off, el)
    if off != len(buf):
        raise ValueError(f"{path}: {len(buf) - off} bytes after the last element")
    return out


def triangles(faces) -> tuple[np.ndarray, np.ndarray]:
    """Faces (an (n, k) array or a list of index arrays) fanned into triangles, with each
    triangle's source face index."""
    if isinstance(faces, np.ndarray) and faces.ndim == 2:
        k = faces.shape[1]
        tris = np.concatenate([faces[:, [0, i, i + 1]] for i in range(1, k - 1)])
        src = np.concatenate([np.arange(len(faces))] * (k - 2))
        return tris.astype(np.int64), src
    tris, src = [], []
    for j, f in enumerate(faces):
        for i in range(1, len(f) - 1):
            tris.append([f[0], f[i], f[i + 1]])
            src.append(j)
    return np.array(tris, dtype=np.int64).reshape(-1, 3), np.array(src, dtype=np.int64)


def encode(vertices: np.ndarray, faces: np.ndarray, face_props: dict | None = None) -> bytes:
    """A binary PLY (for tests and for writing evaluation-frame meshes): float xyz, int faces."""
    faces = np.asarray(faces, dtype=np.int32)
    face_props = face_props or {}
    head = ["ply", "format binary_little_endian 1.0", f"element vertex {len(vertices)}",
            "property float x", "property float y", "property float z", f"element face {len(faces)}",
            "property list uchar int vertex_indices"] + [f"property int {k}" for k in face_props] + ["end_header"]
    v = np.asarray(vertices, dtype="<f4").tobytes()
    k = faces.shape[1]
    dt = np.dtype([("n", "u1"), ("idx", "<i4", (k,))] + [(name, "<i4") for name in face_props])
    rec = np.zeros(len(faces), dtype=dt)
    rec["n"], rec["idx"] = k, faces
    for name, val in face_props.items():
        rec[name] = val
    return ("\n".join(head) + "\n").encode() + v + rec.tobytes()
