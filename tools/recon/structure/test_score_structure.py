"""Tests of the S1 walls/doors/ceiling scorer on a synthetic 4 x 3 m room with a recessed door."""
from __future__ import annotations

import json
import math
import tempfile
import unittest
from pathlib import Path

import numpy as np

import manifest as mf
import score_structure as ss

WALL_IDS = {1: "x0", 2: "x4", 3: "y3", 4: "y0 left", 5: "y0 right", 6: "y0 lintel"}


def room_mesh():
    """Walls (inner faces) of a 4 x 3 x 2.5 m room, a 0.9 m door opening in y = 0 at x 1.5-2.4 with
    its leaf 2 cm behind, a ceiling at 2.5 m."""
    verts, tris, ids = [], [], []

    def quad(p, oid):
        b = len(verts)
        verts.extend(p)
        tris.extend([[b, b + 1, b + 2], [b, b + 2, b + 3]])
        ids.extend([oid, oid])

    quad([[0, 0, 0], [0, 3, 0], [0, 3, 2.5], [0, 0, 2.5]], 1)
    quad([[4, 0, 0], [4, 3, 0], [4, 3, 2.5], [4, 0, 2.5]], 2)
    quad([[0, 3, 0], [4, 3, 0], [4, 3, 2.5], [0, 3, 2.5]], 3)
    quad([[0, 0, 0], [1.5, 0, 0], [1.5, 0, 2.5], [0, 0, 2.5]], 4)
    quad([[2.4, 0, 0], [4, 0, 0], [4, 0, 2.5], [2.4, 0, 2.5]], 5)
    quad([[1.5, 0, 2.0], [2.4, 0, 2.0], [2.4, 0, 2.5], [1.5, 0, 2.5]], 6)
    quad([[1.5, -0.02, 0], [2.4, -0.02, 0], [2.4, -0.02, 2.0], [1.5, -0.02, 2.0]], 7)
    quad([[0, 0, 2.5], [4, 0, 2.5], [4, 3, 2.5], [0, 3, 2.5]], 8)
    return np.array(verts, float), np.array(tris), np.array(ids)


def write_scene(t: Path, sitemap: dict, cam_t=(2.0, 2.0, 1.0)):
    v, tr, ids = room_mesh()
    gt_dir = t / "gt"
    gt_dir.mkdir()
    np.savez_compressed(gt_dir / "mesh_eval.npz", vertices=v.astype(np.float32), triangles=tr.astype(np.int32), object_id=ids.astype(np.int32))
    gt = {"scene": "room0", "coincidence": {"coincide": True},
          "instances": [{"id": i, "class": "wall"} for i in WALL_IDS] + [{"id": 7, "class": "door"}, {"id": 8, "class": "ceiling"}],
          "doors": [{"id": 7, "centre": [1.95, -0.02], "width_m": 0.9, "yaw": 0.0, "z": [0, 2]}],
          "ceiling": {"median_z_m": 2.5}}
    (gt_dir / "gt.json").write_text(json.dumps(gt))
    # The camera at cam_t looking along -y (OpenCV: x right = -x, y down = -z, z forward = -y).
    T = np.eye(4)
    T[:3, :3] = np.array([[-1, 0, 0], [0, 0, -1], [0, -1, 0]], float)
    T[:3, 3] = cam_t
    man = {"format": mf.FORMAT, "T_eval_from_dataset": np.eye(4).ravel().tolist(), "frames": [
        {"index": 0, "t": 0.0, "depth": "d.png", "depth_scale": 1000.0, "rgb": "c.png", "width": 640, "height": 480,
         "fx": 300.0, "fy": 300.0, "cx": 319.5, "cy": 239.5, "T_eval_cam": T.ravel().tolist()}]}
    (t / "manifest.json").write_text(json.dumps(man))
    (t / "used.json").write_text("[0]")
    (t / "sitemap.json").write_text(json.dumps(sitemap))
    return [str(gt_dir), str(t / "sitemap.json"), str(t / "manifest.json"), str(t / "used.json")]


def sitemap(inset=0.01, doors=((1.95, 0.0),), ceiling=None, bound=2.24):
    """The room's walls 12 cm thick with their inner faces `inset` inside the true faces."""
    c = 0.06 - inset  # centre line this far outside the true face
    walls = [
        {"id": "wall-1", "a": [-c, -c], "b": [-c, 3 + c], "thicknessM": 0.12, "heightM": 2.04},
        {"id": "wall-2", "a": [4 + c, -c], "b": [4 + c, 3 + c], "thicknessM": 0.12, "heightM": 2.04},
        {"id": "wall-3", "a": [-c, -c], "b": [4 + c, -c], "thicknessM": 0.12, "heightM": 2.04},
        {"id": "wall-4", "a": [-c, 3 + c], "b": [4 + c, 3 + c], "thicknessM": 0.12, "heightM": 2.04},
    ]
    poly = [[inset, inset], [4 - inset, inset], [4 - inset, 3 - inset], [inset, 3 - inset]]
    return {"format": "vigil-sitemap/1", "rooms": [{"id": "room-1", "polygon": poly}], "walls": walls,
            "doors": [{"centre": list(d)} for d in doors], "ceilingHeightM": ceiling, "ceilingLowerBoundM": bound}


class Structure(unittest.TestCase):
    def test_faces_are_kept_on_the_room_side_only(self):
        xy = ss.wall_face_samples(sitemap())
        # Inner faces only: x = 0.01, 3.99 and y = 0.01, 2.99; never the outer faces.
        self.assertTrue(np.all((np.abs(xy[:, 0] - 0.01) < 1e-9) | (np.abs(xy[:, 0] - 3.99) < 1e-9)
                               | (np.abs(xy[:, 1] - 0.01) < 1e-9) | (np.abs(xy[:, 1] - 2.99) < 1e-9)))
        self.assertGreater(len(xy), 600)

    def test_walls_doors_ceiling(self):
        with tempfile.TemporaryDirectory() as t:
            t = Path(t)
            args = write_scene(t, sitemap())
            ss.main(["--set", "handheld", "--scene", *args, "--out", str(t / "s.json")])
            s = json.loads((t / "s.json").read_text())
        sc = s["scenes"][0]
        w = sc["walls"]
        self.assertEqual(len(ss.HEIGHTS_M), 16)
        # Away from the doorway every sample is 1 cm off; within it, farther from any wall triangle.
        self.assertAlmostEqual(w["doorways_left_out"]["rmse_m"], 0.01, delta=0.0015)
        self.assertGreater(w["rmse_m"], w["doorways_left_out"]["rmse_m"])
        # Ungated: most samples' nearest surface is a wall; in the doorway, the door leaf.
        near = w["nearest_surface_ungated"]["by_class"]
        self.assertEqual(next(iter(near)), "wall")
        self.assertIn("door", near)
        self.assertEqual(len(w["faces"]), 4)
        d = sc["doors"]
        self.assertEqual((d["true_doors"], d["observed"], d["found"]), (1, 1, 1))
        self.assertGreater(d["doors"][0]["observed_share"], 0.95)
        self.assertEqual(sc["ceiling"]["published"], "bound")
        self.assertTrue(sc["ceiling"]["holds"])
        v = s["set_verdicts"]
        self.assertTrue(v["doors"]["pass"] and v["ceiling"]["pass"])
        self.assertTrue(s["internal"])

    def test_an_unseen_door_is_not_counted_and_bad_ceilings_fail(self):
        with tempfile.TemporaryDirectory() as t:
            t = Path(t)
            # The camera behind the far wall, looking the other way: the door is out of view.
            args = write_scene(t, sitemap(doors=(), ceiling=2.6, bound=None), cam_t=(2.0, 3.5, 1.0))
            ss.main(["--set", "x", "--scene", *args, "--out", str(t / "s.json")])
            s = json.loads((t / "s.json").read_text())
        sc = s["scenes"][0]
        self.assertEqual(sc["doors"]["observed"], 0)
        self.assertIsNone(sc["doors"]["recall"])
        self.assertAlmostEqual(sc["ceiling"]["measured_error_m"], 0.1)
        self.assertFalse(sc["ceiling"]["holds"])
        self.assertFalse(s["set_verdicts"]["ceiling"]["pass"])
        self.assertIsNone(s["set_verdicts"]["doors"]["pass"])
        g = ss.score_ceiling({"ceilingLowerBoundM": 2.52}, {"ceiling": {"median_z_m": 2.5}})
        self.assertFalse(g["bound_ok"])
        self.assertTrue(g["bound_ok_within_a_voxel"])

    def test_sets_find_the_runs_that_exist(self):
        with tempfile.TemporaryDirectory() as t:
            t = Path(t)
            (t / "gt" / "room0" / "gt").mkdir(parents=True)
            (t / "gt" / "room0" / "gt" / "gt.json").write_text("{}")
            (t / "hh" / "room0" / "gt" / "keyframes").mkdir(parents=True)
            (t / "hh" / "room0" / "gt" / "keyframes" / "ours_sitemap.json").write_text("{}")
            (t / "rig" / "room0" / "robot" / "run").mkdir(parents=True)
            (t / "rig" / "room0" / "robot" / "run" / "ours_sitemap.json").write_text("{}")
            (t / "rig" / "room1" / "robot" / "run").mkdir(parents=True)  # no ground truth for room1
            (t / "rig" / "room1" / "robot" / "run" / "ours_sitemap.json").write_text("{}")
            s = ss.replica_sets(t / "gt", t / "hh", t / "rig")
        self.assertEqual(len(s["replica handheld keyframes"]), 1)
        self.assertEqual(len(s["replica robot rig, rendered"]), 1)
        self.assertEqual(s["replica person rig, rendered"], [])

    def test_points_in_polygons_and_segments(self):
        self.assertTrue(ss.point_in_polygon([1, 1], [[0, 0], [2, 0], [2, 2], [0, 2]]))
        self.assertFalse(ss.point_in_polygon([3, 1], [[0, 0], [2, 0], [2, 2], [0, 2]]))
        dd = ss.segment_distance(np.array([[0.5, 1.0], [2.0, 0.0]]), np.array([0.0, 0.0]), np.array([1.0, 0.0]))
        self.assertTrue(np.allclose(dd, [1.0, 1.0]))
        a, b = ss.door_opening({"centre": [0, 0], "width_m": 1.0, "yaw": math.pi / 2})
        self.assertTrue(np.allclose(a, [0, -0.5]) and np.allclose(b, [0, 0.5]))


if __name__ == "__main__":
    unittest.main()
