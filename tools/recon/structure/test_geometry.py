"""Tests of the box geometry, the PLY reader, the manifest reader and the Replica ground truth."""
from __future__ import annotations

import json
import math
import tempfile
import unittest
from pathlib import Path

import numpy as np

import boxes
import gt_replica
import manifest as mf
import ply


def box(cx, cy, l, w, yaw, z0, z1):
    return {"centre": [cx, cy], "size": [l, w], "yaw": yaw, "z": [z0, z1]}


class Boxes(unittest.TestCase):
    def test_min_area_rect_of_a_turned_rectangle(self):
        rng = np.random.default_rng(0)
        local = rng.uniform([-1.0, -0.3], [1.0, 0.3], size=(500, 2))
        local = np.vstack([local, [[-1, -0.3], [1, -0.3], [1, 0.3], [-1, 0.3]]])
        a = 0.6
        R = np.array([[math.cos(a), -math.sin(a)], [math.sin(a), math.cos(a)]])
        r = boxes.min_area_rect(local @ R.T + [3.0, -2.0])
        self.assertAlmostEqual(r["size"][0], 2.0, places=9)
        self.assertAlmostEqual(r["size"][1], 0.6, places=9)
        self.assertAlmostEqual(r["yaw"], a, places=9)
        self.assertTrue(np.allclose(r["centre"], [3.0, -2.0]))

    def test_degenerate_point_sets(self):
        self.assertEqual(boxes.min_area_rect(np.array([[1.0, 2.0]]))["size"], [0.0, 0.0])
        r = boxes.min_area_rect(np.array([[0.0, 0.0], [1.0, 1.0], [2.0, 2.0]]))
        self.assertAlmostEqual(r["size"][0], math.sqrt(8))
        self.assertAlmostEqual(r["size"][1], 0.0)

    def test_box_of_points_spans_lowest_to_highest(self):
        b = boxes.box_of_points(np.array([[0, 0, 0.1], [1, 0, 0.5], [1, 0.5, 0.9], [0, 0.5, 0.2]]))
        self.assertEqual(b["z"], [0.1, 0.9])
        self.assertAlmostEqual(b["size"][0] * b["size"][1], 0.5)

    def test_iou3d(self):
        a = box(0, 0, 2, 1, 0, 0, 1)
        self.assertAlmostEqual(boxes.iou3d(a, a), 1.0)
        # Half the footprint, same height: 1 / (2 + 2 - 1).
        self.assertAlmostEqual(boxes.iou3d(a, box(1, 0, 2, 1, 0, 0, 1)), 1 / 3)
        # Half the height: intersection 1, union 2 + 1 - 1.
        self.assertAlmostEqual(boxes.iou3d(a, box(0, 0, 2, 1, 0, 0.5, 1)), 0.5)
        self.assertEqual(boxes.iou3d(a, box(0, 0, 2, 1, 0, 1.5, 2)), 0.0)
        # A long side turned by pi is the same box; a quarter turn of a square too.
        self.assertAlmostEqual(boxes.iou3d(a, box(0, 0, 2, 1, math.pi, 0, 1)), 1.0)
        sq = box(0, 0, 1, 1, 0, 0, 1)
        self.assertAlmostEqual(boxes.iou3d(sq, box(0, 0, 1, 1, math.pi / 2, 0, 1)), 1.0)
        # A unit square and itself turned by 45 degrees: the octagon's area 2(sqrt 2 - 1).
        inter = 2 * (math.sqrt(2) - 1)
        self.assertAlmostEqual(boxes.iou3d(sq, box(0, 0, 1, 1, math.pi / 4, 0, 1)), inter / (2 - inter))


class Ply(unittest.TestCase):
    def test_round_trip_quads_with_object_ids(self):
        v = np.array([[0, 0, 0], [1, 0, 0], [1, 1, 0], [0, 1, 0], [0, 0, 1]], dtype=float)
        f = np.array([[0, 1, 2, 3], [0, 1, 4, 4]])
        with tempfile.TemporaryDirectory() as t:
            p = Path(t) / "m.ply"
            p.write_bytes(ply.encode(v, f, {"object_id": np.array([7, 9])}))
            m = ply.read(p)
        self.assertTrue(np.allclose(np.stack([m["vertex"][k] for k in "xyz"], 1), v))
        self.assertEqual(m["face"]["vertex_indices"].tolist(), f.tolist())
        self.assertEqual(m["face"]["object_id"].tolist(), [7, 9])
        tris, src = ply.triangles(m["face"]["vertex_indices"])
        self.assertEqual(tris.tolist(), [[0, 1, 2], [0, 1, 4], [0, 2, 3], [0, 4, 4]])
        self.assertEqual(src.tolist(), [0, 1, 0, 1])

    def test_mixed_face_sizes_and_bad_files(self):
        head = b"ply\nformat binary_little_endian 1.0\nelement vertex 4\nproperty float x\nproperty float y\nproperty float z\n" \
               b"element face 2\nproperty list uchar int vertex_indices\nend_header\n"
        body = np.zeros((4, 3), "<f4").tobytes() + bytes([3]) + np.array([0, 1, 2], "<i4").tobytes() + bytes([4]) + np.array([0, 1, 2, 3], "<i4").tobytes()
        with tempfile.TemporaryDirectory() as t:
            p = Path(t) / "m.ply"
            p.write_bytes(head + body)
            m = ply.read(p)
            self.assertEqual([len(x) for x in m["face"]["vertex_indices"]], [3, 4])
            self.assertEqual(ply.triangles(m["face"]["vertex_indices"])[0].tolist(), [[0, 1, 2], [0, 1, 2], [0, 2, 3]])
            p.write_bytes(head.replace(b"binary_little_endian", b"ascii") + body)
            with self.assertRaises(ValueError):
                ply.read(p)
            p.write_bytes(head + body + b"x")
            with self.assertRaises(ValueError):
                ply.read(p)


def write_manifest(d: Path, T=None) -> Path:
    T = np.eye(4) if T is None else T
    cam = np.eye(4)
    man = {"format": mf.FORMAT, "T_eval_from_dataset": T.reshape(-1).tolist(), "frames": [
        {"index": 3, "t": 0.0, "depth": "d3.png", "depth_scale": 1000.0, "rgb": "c3.png", "width": 4, "height": 2,
         "fx": 2.0, "fy": 2.0, "cx": 1.5, "cy": 0.5, "T_eval_cam": cam.reshape(-1).tolist()}]}
    (d / "manifest.json").write_text(json.dumps(man))
    return d / "manifest.json"


class Manifest(unittest.TestCase):
    def test_frames_used_forms_and_backprojection(self):
        from PIL import Image

        with tempfile.TemporaryDirectory() as t:
            t = Path(t)
            m = mf.load(write_manifest(t))
            for used in ([3], {"frames": [3]}, {"frames": [{"index": 3}]}, {"indices": [3]}):
                (t / "u.json").write_text(json.dumps(used))
                self.assertEqual([f["index"] for f in mf.frames_used(m, t / "u.json")], [3])
            (t / "u.json").write_text("[4]")
            with self.assertRaises(ValueError):
                mf.frames_used(m, t / "u.json")
            # A frames_used.json that is a manifest of its own: its frames, poses and paths.
            sub = t / "run"
            sub.mkdir()
            T = np.eye(4)
            T[0, 3] = 5.0
            write_manifest(sub, T)
            other = json.loads((sub / "manifest.json").read_text())
            other["frames"][0]["T_eval_cam"] = T.ravel().tolist()
            (sub / "frames_used.json").write_text(json.dumps(other))
            fu = mf.frames_used(m, sub / "frames_used.json")
            self.assertEqual(fu[0]["T_eval_cam"][0, 3], 5.0)
            self.assertEqual(mf.resolve(fu[0], "d3.png"), sub / "d3.png")
            Image.fromarray(np.array([[1000, 0, 2000, 4000], [500, 500, 500, 500]], dtype=np.uint16)).save(t / "d3.png")
            fr = m["frames"][0]
            d = mf.depth_m(m, fr)
            self.assertEqual(d[0].tolist(), [1.0, 0.0, 2.0, 0.0])  # 4 m is beyond the 3 m limit
            p = mf.backproject(d, fr)
            # Pixel (0, 0) at 1 m: x = (0 - 1.5) / 2, y = (0 - 0.5) / 2.
            self.assertTrue(np.allclose(p[0], [-0.75, -0.25, 1.0]))
            self.assertEqual(len(p), 6)
        with self.assertRaises(ValueError):
            mf.mat4([[1, 0], [0, 1]])


class GtReplica(unittest.TestCase):
    def test_instances_kinds_doors_ceiling_in_the_eval_frame(self):
        # A 1 x 0.5 x 0.8 "sink" box (two quads: bottom and top), a door slab, a ceiling at 2.5,
        # a bathtub, and a class outside the table; the dataset frame is the eval frame moved up 1 m.
        quads, verts, ids = [], [], []

        def quad(pts, oid):
            base = len(verts)
            verts.extend(pts)
            quads.append([base, base + 1, base + 2, base + 3])
            ids.append(oid)

        quad([[0, 0, -1], [1, 0, -1], [1, 0.5, -1], [0, 0.5, -1]], 1)
        quad([[0, 0, -0.2], [1, 0, -0.2], [1, 0.5, -0.2], [0, 0.5, -0.2]], 1)
        quad([[3, 0, -1], [3.9, 0, -1], [3.9, 0.04, 1.0], [3, 0.04, 1.0]], 2)
        for x in (0, 1, 2):
            quad([[x, 0, 1.5], [x + 1, 0, 1.5], [x + 1, 4, 1.5], [x, 4, 1.5]], 3)
        quad([[0, 0, 1.4], [0.1, 0, 1.4], [0.1, 0.1, 1.4], [0, 0.1, 1.4]], 3)
        quad([[2, 2, -1], [3, 2, -1], [3, 3, -0.5], [2, 3, -0.5]], 4)
        quad([[2, 0, -1], [2.2, 0, -1], [2.2, 0.2, -0.5], [2, 0.2, -0.5]], 5)
        info = {"objects": [{"id": 1, "class_name": "sink"}, {"id": 2, "class_name": "door"}, {"id": 3, "class_name": "ceiling"},
                            {"id": 4, "class_name": "bathtub"}, {"id": 5, "class_name": "vase"}]}
        T = np.eye(4)
        T[2, 3] = 1.0
        with tempfile.TemporaryDirectory() as t:
            t = Path(t)
            sem = t / "mesh_semantic.ply"
            sem.write_bytes(ply.encode(np.array(verts, float), np.array(quads), {"object_id": np.array(ids)}))
            (t / "info.json").write_text(json.dumps(info))
            man = write_manifest(t, T)
            gt_replica.main(["extract", "--semantic", str(sem), "--info", str(t / "info.json"), "--manifest", str(man), "--scene", "room0", "--out", str(t / "gt")])
            gt = json.loads((t / "gt" / "gt.json").read_text())
            npz = np.load(t / "gt" / "mesh_eval.npz")
        self.assertEqual(gt["replica_scene"], "room_0")
        self.assertEqual(gt["classes_found"], {"bathtub": 1, "ceiling": 1, "door": 1, "sink": 1, "vase": 1})
        self.assertEqual(gt["unmapped_classes"], ["ceiling", "door", "vase"])
        sink = next(i for i in gt["instances"] if i["class"] == "sink")
        self.assertEqual(sink["kind"], "Sink")
        self.assertTrue(np.allclose(sink["box"]["z"], [0.0, 0.8]))
        self.assertTrue(np.allclose(sorted(sink["box"]["size"]), [0.5, 1.0]))
        self.assertTrue(next(i for i in gt["instances"] if i["class"] == "bathtub")["no_product_kind"])
        self.assertEqual(len(gt["doors"]), 1)
        self.assertAlmostEqual(gt["doors"][0]["width_m"], 0.9, places=6)  # float32 vertices
        self.assertTrue(np.allclose(gt["doors"][0]["centre"], [3.45, 0.02]))
        # Ceiling faces' centroids: three quads at 2.5 and a small one at 2.4 -> median 2.5;
        # area-weighted 2.5 as well.
        self.assertAlmostEqual(gt["ceiling"]["median_z_m"], 2.5)
        self.assertAlmostEqual(gt["ceiling"]["area_weighted_median_z_m"], 2.5)
        self.assertEqual(gt["ceiling"]["faces"], 4)
        self.assertAlmostEqual(float(npz["vertices"][:, 2].min()), 0.0)

    def test_all_scenes_driver(self):
        v = np.array([[0, 0, 0], [1, 0, 0], [1, 1, 0], [0, 1, 0]], float)
        f = np.array([[0, 1, 2, 3]])
        with tempfile.TemporaryDirectory() as t:
            t = Path(t)
            hab = t / "replica" / "room_0" / "habitat"
            hab.mkdir(parents=True)
            (hab / "mesh_semantic.ply").write_bytes(ply.encode(v, f, {"object_id": np.array([1])}))
            (hab / "info_semantic.json").write_text(json.dumps({"objects": [{"id": 1, "class_name": "floor"}]}))
            (t / "renders").mkdir()
            (t / "renders" / "room0_mesh.ply").write_bytes(ply.encode(v, f))
            (t / "man" / "room0").mkdir(parents=True)
            write_manifest(t / "man" / "room0")
            gt_replica.main(["all", "--replica", str(t / "replica"), "--renders", str(t / "renders"), "--manifests", str(t / "man"),
                             "--out", str(t / "out"), "--scenes", "room0"])
            s = json.loads((t / "out" / "summary.json").read_text())
        self.assertTrue(s["room0"]["coincide"])
        self.assertEqual(s["room0"]["classes"], {"floor": 1})
        self.assertIsNone(s["room0"]["ceiling_m"])

    def test_coincidence_both_ways(self):
        v = np.array([[0, 0, 0], [1, 0, 0], [1, 1, 0], [0, 1, 0]], float)
        f = np.array([[0, 1, 2, 3]])
        with tempfile.TemporaryDirectory() as t:
            t = Path(t)
            (t / "a.ply").write_bytes(ply.encode(v, f, {"object_id": np.array([1])}))
            (t / "b.ply").write_bytes(ply.encode(v + [0, 0, 0.0005], f))
            (t / "c.ply").write_bytes(ply.encode(v + [0, 0, 0.002], f))
            gt_replica.main(["check", "--semantic", str(t / "a.ply"), "--render", str(t / "b.ply"), "--out", str(t / "ab.json")])
            gt_replica.main(["check", "--semantic", str(t / "a.ply"), "--render", str(t / "c.ply"), "--out", str(t / "ac.json")])
            ab, ac = json.loads((t / "ab.json").read_text()), json.loads((t / "ac.json").read_text())
        self.assertTrue(ab["coincide"])
        self.assertAlmostEqual(ab["semantic_to_render"]["mean_m"], 0.0005, places=6)
        self.assertFalse(ac["coincide"])


if __name__ == "__main__":
    unittest.main()
