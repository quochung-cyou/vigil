#!/usr/bin/env python3
"""Tests for tools/humans/pack_outputs.py --check (no gltfpack, no Blender):

    python3 tools/humans/test_pack_outputs.py
"""

import json
import os
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "assets"))
import pack_glb  # noqa: E402
import pack_outputs  # noqa: E402


def glb(packed: bool, mesh_name: str = "base") -> bytes:
    js = {"asset": {"version": "2.0"}, "meshes": [{"name": mesh_name, "primitives": []}]}
    if packed:
        js["extensionsUsed"] = ["EXT_meshopt_compression"]
    return pack_glb.write_glb(js, b"")


class PackOutputs(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.dir = Path(self.tmp.name)

    def tearDown(self):
        self.tmp.cleanup()

    def write(self, data: bytes, entry: dict) -> None:
        (self.dir / "c.glb").write_bytes(data)
        manifest = {"characters": {"c": {"files": {"lod0": {"file": "c.glb", **entry}}}}}
        (self.dir / "manifest.json").write_text(json.dumps(manifest))

    def test_a_packed_file_with_its_record_passes(self):
        data = glb(True)
        self.write(data, {"bytes": len(data), "pack": {"tool": "gltfpack"}})
        self.assertEqual(pack_outputs.check(self.dir), [])

    def test_an_unpacked_file_fails(self):
        data = glb(False)
        self.write(data, {"bytes": len(data), "pack": {"tool": "gltfpack"}})
        self.assertTrue(any("not packed" in f for f in pack_outputs.check(self.dir)))

    def test_a_stale_size_or_missing_record_fails(self):
        data = glb(True)
        self.write(data, {"bytes": len(data) + 1})
        fails = pack_outputs.check(self.dir)
        self.assertTrue(any("manifest says" in f for f in fails), fails)
        self.assertTrue(any("no pack record" in f for f in fails), fails)

    def test_an_unnamed_mesh_fails(self):
        data = glb(True, mesh_name="")
        self.write(data, {"bytes": len(data), "pack": {}})
        self.assertTrue(any("has no name" in f for f in pack_outputs.check(self.dir)))


if __name__ == "__main__":
    unittest.main()
