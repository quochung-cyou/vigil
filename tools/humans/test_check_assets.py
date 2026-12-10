"""Unit tests for tools/humans/check_assets.py and the pose data (python3 -m unittest discover tools/humans)."""
import json
import os
import struct
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import check_assets as K  # noqa: E402
import lod_budget as B  # noqa: E402
import poses as P  # noqa: E402


def write_glb(path, gltf):
    js = json.dumps(gltf).encode()
    js += b" " * ((4 - len(js) % 4) % 4)
    body = struct.pack("<I4s", len(js), b"JSON") + js
    with open(path, "wb") as fh:
        fh.write(struct.pack("<4sII", b"glTF", 2, 12 + len(body)) + body)


def gltf(clips=("Standing",), joints=("pelvis", "head"), tris=10, skinned=True, mime="image/webp"):
    nodes = [{"name": j} for j in joints]
    mesh_node = {"name": "body", "mesh": 0}
    if skinned:
        mesh_node["skin"] = 0
    nodes.append(mesh_node)
    return {
        "asset": {"version": "2.0"},
        "nodes": nodes,
        "meshes": [{"name": "base", "primitives": [{"attributes": {"POSITION": 0}, "indices": 1}]}],
        "accessors": [{"count": tris * 3}, {"count": tris * 3}],
        "skins": [{"joints": list(range(len(joints)))}],
        "animations": [{"name": c} for c in clips],
        "images": [{"mimeType": mime}],
    }


class CheckAssets(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.mkdtemp()
        json.dump({"bones": [{"name": "pelvis"}, {"name": "head"}]}, open(os.path.join(self.dir, "skeleton.json"), "w"))
        open(os.path.join(self.dir, "LICENSES.md"), "w").write("| a | CC0 |\n")

    def manifest(self, files):
        m = {"budgets": {"triangles": {"lod0": 100, "lod1": 20}, "maxGlbBytes": 100000},
             "requiredClips": ["Standing"],
             "characters": {"c": {"files": files, "previews": [], "sex": "female",
                                  "surfaces": {"base": "skin_light"}, "nirAlbedo": {"skin_light": 0.55}}}}
        json.dump(m, open(os.path.join(self.dir, "manifest.json"), "w"))

    def test_every_mesh_needs_a_surface_and_every_character_a_sex(self):
        write_glb(os.path.join(self.dir, "c.glb"), gltf(tris=50))
        write_glb(os.path.join(self.dir, "c_lod1.glb"), gltf(tris=15))
        self.manifest({"lod0": {"file": "c.glb"}, "lod1": {"file": "c_lod1.glb"}})
        m = json.load(open(os.path.join(self.dir, "manifest.json")))
        m["characters"]["c"]["surfaces"] = {}
        del m["characters"]["c"]["sex"]
        json.dump(m, open(os.path.join(self.dir, "manifest.json"), "w"))
        fails, _ = K.check(self.dir)
        self.assertTrue(any("'base' has no surface" in f for f in fails), fails)
        self.assertTrue(any("sex must be" in f for f in fails), fails)

    def test_a_crushed_body_fails(self):
        write_glb(os.path.join(self.dir, "c.glb"), gltf(tris=50))
        write_glb(os.path.join(self.dir, "c_lod1.glb"), gltf(tris=15))
        self.manifest({"lod0": {"file": "c.glb"}, "lod1": {"file": "c_lod1.glb"}})
        m = json.load(open(os.path.join(self.dir, "manifest.json")))
        m["budgets"]["skinFloorTriangles"] = {"lod1": 20}
        json.dump(m, open(os.path.join(self.dir, "manifest.json"), "w"))
        fails, _ = K.check(self.dir)
        self.assertEqual(fails, ["c/lod1: body mesh 'base' has 15 triangles < 20"])

    def test_counts_triangles_per_instance(self):
        g = gltf(tris=7)
        g["nodes"].append({"name": "copy", "mesh": 0, "skin": 0})
        self.assertEqual(K.triangles(g), 14)

    def test_clean_assets_pass(self):
        write_glb(os.path.join(self.dir, "c.glb"), gltf(tris=50))
        write_glb(os.path.join(self.dir, "c_lod1.glb"), gltf(tris=15))
        self.manifest({"lod0": {"file": "c.glb"}, "lod1": {"file": "c_lod1.glb"}})
        fails, rows = K.check(self.dir)
        self.assertEqual(fails, [])
        self.assertEqual([r[1] for r in rows], [50, 15])

    def test_every_failure_is_reported(self):
        write_glb(os.path.join(self.dir, "c.glb"),
                  gltf(clips=("Walking",), joints=("pelvis",), tris=500, skinned=False, mime="image/png"))
        self.manifest({"lod0": {"file": "c.glb"}, "lod1": {"file": "missing.glb"}})
        fails, _ = K.check(self.dir)
        text = "\n".join(fails)
        for needle in ("triangles >", "skin joints differ", "without a skin", "missing clips", "non-WebP", "missing missing.glb"):
            self.assertIn(needle, text)

    def test_far_lod_has_its_own_budget_and_must_exist(self):
        m = {"budgets": {"triangles": {"lod0": 100, "lod1": 20, "lod2": 5}, "maxGlbBytes": 100000},
             "requiredClips": ["Standing"], "requiredLods": ["lod0", "lod1", "lod2"],
             "characters": {"c": {"files": {"lod0": {"file": "c.glb"}, "lod1": {"file": "c_lod1.glb"}},
                                  "previews": [], "sex": "female",
                                  "surfaces": {"base": "skin_light"}, "nirAlbedo": {"skin_light": 0.55}}}}
        write_glb(os.path.join(self.dir, "c.glb"), gltf(tris=50))
        write_glb(os.path.join(self.dir, "c_lod1.glb"), gltf(tris=15))
        json.dump(m, open(os.path.join(self.dir, "manifest.json"), "w"))
        fails, _ = K.check(self.dir)
        self.assertEqual(fails, ["c: no lod2 file"])
        # Present but over its budget, and missing a clip.
        write_glb(os.path.join(self.dir, "c_lod2.glb"), gltf(tris=8, clips=("Walking",)))
        m["characters"]["c"]["files"]["lod2"] = {"file": "c_lod2.glb"}
        json.dump(m, open(os.path.join(self.dir, "manifest.json"), "w"))
        fails, _ = K.check(self.dir)
        self.assertIn("c/lod2: 8 triangles > 5", fails)
        self.assertIn("c/lod2: missing clips ['Standing']", fails)
        # Within budget with every clip and the shared skeleton: clean.
        write_glb(os.path.join(self.dir, "c_lod2.glb"), gltf(tris=4))
        self.assertEqual(K.check(self.dir)[0], [])

    def test_missing_licence_fails(self):
        write_glb(os.path.join(self.dir, "c.glb"), gltf())
        self.manifest({"lod0": {"file": "c.glb"}})
        open(os.path.join(self.dir, "LICENSES.md"), "w").write("| x | NOT FOUND |\n")
        fails, _ = K.check(self.dir)
        self.assertTrue(any("licence" in f for f in fails))


class ShareBudget(unittest.TestCase):
    def test_low_poly_garment_keeps_its_floor(self):
        # Body 9000, shirt 4000, trousers modelled in 392 triangles; LOD1-like budget.
        counts = {"body": 9000, "shirt": 4000, "trousers": 392}
        floors = {"shirt": 360, "trousers": 360}
        r = B.share_budget(counts, floors, 1500)
        for garment in ("trousers", "shirt"):
            self.assertGreaterEqual(counts[garment] * r[garment], 360 - 1e-6)
        kept = sum(counts[n] * r[n] for n in counts)
        self.assertAlmostEqual(kept, 1500, delta=1.0)
        # The body (no floor) takes what the garments' floors leave.
        self.assertLess(r["body"], r["shirt"])
        self.assertAlmostEqual(r["trousers"], 360 / 392)

    def test_uniform_when_no_floor_binds(self):
        r = B.share_budget({"a": 1000, "b": 3000}, {"a": 100, "b": 100}, 2000)
        self.assertAlmostEqual(r["a"], 0.5)
        self.assertAlmostEqual(r["b"], 0.5)

    def test_everything_kept_when_the_budget_allows(self):
        self.assertEqual(B.share_budget({"a": 100, "b": 50}, {}, 1000), {"a": 1.0, "b": 1.0})

    def test_floors_win_over_the_budget(self):
        r = B.share_budget({"a": 1000, "b": 1000}, {"a": 400, "b": 400}, 500)
        self.assertAlmostEqual(r["a"], 0.4)
        self.assertAlmostEqual(r["b"], 0.4)


class PoseData(unittest.TestCase):
    def test_every_required_state_has_a_clip(self):
        clips = P.clips()
        for state in P.REQUIRED:
            self.assertIn(state, clips)
        for alias, target in P.ALIASES.items():
            self.assertIn(target, clips)

    def test_walk_cycles_loop(self):
        for name in ("Walking", "WalkingWithAid", "WalkingBrisk"):
            c = P.clips()[name]
            self.assertTrue(c["loop"])
            self.assertEqual(len(c["keys"]), c["frames"] + 1)
            self.assertEqual(c["keys"][0], c["keys"][-1])

    def test_gait_curves_are_periodic_and_in_range(self):
        for table, lo, hi in ((P.GAIT_HIP, -15, 35), (P.GAIT_KNEE, 0, 65), (P.GAIT_ANKLE, -20, 15)):
            self.assertAlmostEqual(P.interp(table, 0), P.interp(table, 100))
            for pct in range(0, 101, 5):
                self.assertTrue(lo <= P.interp(table, pct) <= hi)

    def test_left_and_right_mirror(self):
        self.assertEqual(P.mirror((0.2, 0.5, -1.0), "r"), (-0.2, 0.5, -1.0))
        self.assertEqual(P.mirror((0.2, 0.5, -1.0), "l"), (0.2, 0.5, -1.0))


if __name__ == "__main__":
    unittest.main()
