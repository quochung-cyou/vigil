"""Ground-truth meshes as Open3D triangle meshes, every face kept.

Open3D's readers keep only triangles: its OBJ reader skips other polygons
("Skipping non-triangle primitive geometry"), and its PLY reader stops at the
first one ("RPly: Aborted by user"), leaving part of the mesh. ICL-NUIM's
living room (a Wings 3D export) is mostly quads and larger polygons, and
Replica's meshes are quads. So OBJ and binary little-endian PLY files are
read here: the vertices, and every face fanned into triangles (the faces of
these exports are planar convex polygons). Other files go through Open3D.
"""

from __future__ import annotations

from pathlib import Path

import numpy as np

PLY_TYPES = {
    "char": "i1", "int8": "i1", "uchar": "u1", "uint8": "u1", "short": "<i2", "int16": "<i2", "ushort": "<u2", "uint16": "<u2",
    "int": "<i4", "int32": "<i4", "uint": "<u4", "uint32": "<u4", "float": "<f4", "float32": "<f4", "double": "<f8", "float64": "<f8",
}


def fan(polys: list[list[int]]) -> np.ndarray:
    return np.asarray([(p[0], p[k], p[k + 1]) for p in polys for k in range(1, len(p) - 1)], np.int64).reshape(-1, 3)


def read_obj(path: Path) -> tuple[np.ndarray, np.ndarray]:
    verts: list[list[float]] = []
    polys: list[list[int]] = []
    with open(path, "r", errors="replace") as f:
        for line in f:
            if line.startswith("v "):
                verts.append([float(x) for x in line.split()[1:4]])
            elif line.startswith("f "):
                idx = []
                for tok in line.split()[1:]:
                    i = int(tok.split("/")[0])
                    idx.append(i - 1 if i > 0 else len(verts) + i)
                polys.append(idx)
    return np.asarray(verts, float).reshape(-1, 3), fan(polys)


def read_ply(path: Path) -> tuple[np.ndarray, np.ndarray] | None:
    """Vertices and fanned faces of a binary little-endian PLY; None for other PLY forms."""
    with open(path, "rb") as f:
        if f.readline().strip() != b"ply":
            return None
        elements: list[tuple[str, int, list]] = []
        fmt = None
        while True:
            line = f.readline()
            if not line:
                return None
            w = line.decode("ascii", "replace").split()
            if not w:
                continue
            if w[0] == "format":
                fmt = w[1]
            elif w[0] == "element":
                elements.append((w[1], int(w[2]), []))
            elif w[0] == "property":
                elements[-1][2].append(w[1:])
            elif w[0] == "end_header":
                break
        if fmt != "binary_little_endian":
            return None
        body = f.read()
    off = 0
    verts = faces = None
    for name, count, props in elements:
        if any(p[0] == "list" for p in props):
            if name != "face" or len(props) != 1:
                return None
            _, ct, it, _ = props[0]
            cdt, idt = np.dtype(PLY_TYPES[ct]), np.dtype(PLY_TYPES[it])
            n0 = int(np.frombuffer(body, cdt, 1, off)[0]) if count else 0
            rec = np.dtype([("n", cdt), ("i", idt, (n0,))])
            arr = np.frombuffer(body, rec, count, off) if count else np.zeros(0, rec)
            if count and np.all(arr["n"] == n0):
                faces = fan(arr["i"].tolist()) if n0 != 3 else arr["i"].astype(np.int64)
                off += rec.itemsize * count
            else:  # mixed polygon sizes: walk them
                polys = []
                for _ in range(count):
                    n = int(np.frombuffer(body, cdt, 1, off)[0])
                    off += cdt.itemsize
                    polys.append(np.frombuffer(body, idt, n, off).tolist())
                    off += idt.itemsize * n
                faces = fan(polys)
        else:
            dt = np.dtype([(p[1], PLY_TYPES[p[0]]) for p in props])
            arr = np.frombuffer(body, dt, count, off)
            off += dt.itemsize * count
            if name == "vertex":
                verts = np.stack([arr["x"], arr["y"], arr["z"]], 1).astype(np.float64)
    if verts is None:
        return None
    return verts, faces if faces is not None else np.zeros((0, 3), np.int64)


def read_mesh(path: Path):
    import open3d as o3d

    path = Path(path)
    vt = None
    if path.suffix.lower() == ".obj":
        vt = read_obj(path)
    elif path.suffix.lower() == ".ply":
        vt = read_ply(path)
    if vt is None:
        return o3d.io.read_triangle_mesh(str(path))
    v, t = vt
    return o3d.geometry.TriangleMesh(o3d.utility.Vector3dVector(v), o3d.utility.Vector3iVector(t.astype(np.int32)))
