#!/usr/bin/env python3
"""Compare two plain (unpacked) GLBs accessor by accessor.

For a build that should be reproducible: says whether the JSON chunks are
equal and, for every accessor, whether its data is byte-identical, the same
elements in another order (index lists: the same triangles reordered, or
with their corners rotated), or different values.

    python3 tools/assets/glb_diff.py A.glb B.glb     exit 1 if anything differs
    python3 tools/assets/glb_diff.py --check         self-test
"""

from __future__ import annotations

import json
import struct
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from pack_glb import read_glb  # noqa: E402

SIZES = {5120: 1, 5121: 1, 5122: 2, 5123: 2, 5125: 4, 5126: 4}
FMT = {5120: "b", 5121: "B", 5122: "h", 5123: "H", 5125: "I", 5126: "f"}
COMPS = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4, "MAT4": 16}


def elements(js: dict, bin_: bytes, i: int) -> list[tuple]:
    a = js["accessors"][i]
    v = js["bufferViews"][a["bufferView"]]
    n, ct = COMPS[a["type"]], a["componentType"]
    size = SIZES[ct] * n
    stride = v.get("byteStride", size)
    start = v.get("byteOffset", 0) + a.get("byteOffset", 0)
    return [struct.unpack_from(f"<{n}{FMT[ct]}", bin_, start + k * stride) for k in range(a["count"])]


def triangles(idx: list[tuple]) -> list[tuple]:
    flat = [t[0] for t in idx]
    out = []
    for k in range(0, len(flat) - 2, 3):
        t = flat[k:k + 3]
        r = min(range(3), key=lambda j: (t[j], t[(j + 1) % 3]))
        out.append(tuple(t[r:] + t[:r]))  # rotation-normalised, winding kept
    return out


def index_accessors(js: dict) -> set[int]:
    return {p["indices"] for m in js.get("meshes", []) for p in m["primitives"] if "indices" in p}


def diff(a: bytes, b: bytes) -> list[str]:
    ja, ba = read_glb(a)
    jb, bb = read_glb(b)
    out = []
    if json.dumps(ja, sort_keys=True) != json.dumps(jb, sort_keys=True):
        out.append("JSON chunks differ")
        if len(ja.get("accessors", [])) != len(jb.get("accessors", [])):
            return out
    idx = index_accessors(ja)
    for i in range(len(ja.get("accessors", []))):
        ea, eb = elements(ja, ba, i), elements(jb, bb, i)
        if ea == eb:
            continue
        if i in idx and sorted(triangles(ea)) == sorted(triangles(eb)):
            out.append(f"accessor {i}: the same triangles in another order")
        elif i not in idx and sorted(ea) == sorted(eb):
            out.append(f"accessor {i}: the same elements in another order")
        else:
            n = sum(1 for x, y in zip(ea, eb) if x != y)
            out.append(f"accessor {i}: {n} of {len(ea)} elements differ")
    return out


def self_test() -> int:
    from pack_glb import write_glb
    pos = struct.pack("<9f", 0, 0, 0, 1, 0, 0, 0, 1, 0)
    def glb(indices: tuple) -> bytes:
        ib = struct.pack("<6H", *indices)
        js = {"asset": {"version": "2.0"}, "buffers": [{"byteLength": 48}],
              "bufferViews": [{"buffer": 0, "byteOffset": 0, "byteLength": 36}, {"buffer": 0, "byteOffset": 36, "byteLength": 12}],
              "accessors": [{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3"},
                            {"bufferView": 1, "componentType": 5123, "count": 6, "type": "SCALAR"}],
              "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "indices": 1}]}]}
        return write_glb(js, pos + ib)
    a = glb((0, 1, 2, 2, 1, 0))
    assert diff(a, a) == []
    assert diff(a, glb((1, 2, 0, 2, 1, 0))) == ["accessor 1: the same triangles in another order"], "corners rotated"
    assert diff(a, glb((2, 1, 0, 0, 1, 2))) == ["accessor 1: the same triangles in another order"]
    assert diff(a, glb((0, 1, 2, 0, 1, 2))) == ["accessor 1: 2 of 6 elements differ"]
    print("glb_diff: self-test OK")
    return 0


def main() -> int:
    args = sys.argv[1:]
    if args == ["--check"]:
        return self_test()
    if len(args) != 2:
        print(__doc__)
        return 2
    out = diff(Path(args[0]).read_bytes(), Path(args[1]).read_bytes())
    for line in out:
        print(f"glb_diff: {line}")
    print(f"glb_diff: {'identical' if not out else 'differ'}")
    return 1 if out else 0


if __name__ == "__main__":
    sys.exit(main())
