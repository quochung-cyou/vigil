"""Self-tests of manifest.py, geometry.py and meshio.py on made-up scenes
(run: venv/bin/python -I -m unittest discover -s tools/recon -p 'test_*.py')."""

from __future__ import annotations

import json
import math
import tempfile
import unittest
from pathlib import Path

import numpy as np

try:
    import open3d as o3d
except ImportError:  # the stdlib-only fetch tests still run under a bare python
    o3d = None

if o3d is not None:
    import geometry
    import manifest
    import meshio


def box_room(size=(4.0, 3.0, 2.5)) -> "o3d.geometry.TriangleMesh":
    """A closed box room, floor at z = 0, inward faces."""
    m = o3d.geometry.TriangleMesh.create_box(*size)
    m.compute_vertex_normals()
    return m


def render_depth(scene, T: np.ndarray, w: int, h: int, f: float) -> np.ndarray:
    """Planar depth (metres) of a pinhole camera T (OpenCV axes) in `scene`."""
    u, v = np.meshgrid(np.arange(w), np.arange(h))
    cx, cy = (w - 1) / 2, (h - 1) / 2
    d = np.stack([(u - cx) / f, (v - cy) / f, np.ones_like(u, float)], -1).reshape(-1, 3)
    dirs = d @ T[:3, :3].T
    norm = np.linalg.norm(dirs, axis=1, keepdims=True)
    rays = np.concatenate([np.tile(T[:3, 3], (len(d), 1)), dirs / norm], 1).astype(np.float32)
    t = scene.cast_rays(o3d.core.Tensor(rays))["t_hit"].numpy()
    z = (t / norm[:, 0]).reshape(h, w)
    z[~np.isfinite(z)] = 0
    return z


def look_at(c, target) -> np.ndarray:
    c, target = np.asarray(c, float), np.asarray(target, float)
    zf = target - c
    zf /= np.linalg.norm(zf)
    x = np.cross(zf, [0, 0, 1.0])
    x /= np.linalg.norm(x)
    y = np.cross(zf, x)
    T = np.eye(4)
    T[:3, 0], T[:3, 1], T[:3, 2], T[:3, 3] = x, y, zf, c
    return T


@unittest.skipIf(o3d is None, "open3d not installed")
class Manifest(unittest.TestCase):
    def test_quaternion_pose(self):
        T = manifest.quat_pose(1, 2, 3, 0, 0, math.sin(math.pi / 4), math.cos(math.pi / 4))
        np.testing.assert_allclose(T[:3, :3] @ [1, 0, 0], [0, 1, 0], atol=1e-12)
        np.testing.assert_allclose(T[:3, 3], [1, 2, 3])

    def test_associate_takes_nearest_pairs_once(self):
        pairs = manifest.associate([0.0, 0.033, 0.066], [0.001, 0.030, 0.2], 0.02)
        self.assertEqual(pairs, [(0, 0), (1, 1)])

    def test_rotation_to_z(self):
        for up in ([0, -1, 0], [0, 0, -1], [1, 1, 1], [0, 0, 1]):
            R = manifest.rotation_to_z(np.array(up, float))
            np.testing.assert_allclose(R @ (np.array(up) / np.linalg.norm(up)), [0, 0, 1], atol=1e-12)
            np.testing.assert_allclose(R @ R.T, np.eye(3), atol=1e-12)

    def test_floor_fit_recovers_a_tilted_y_down_room(self):
        # A room with y down (as POV-Ray-like data has), floor at y = 1.2.
        m = box_room()
        R = np.array([[1.0, 0, 0], [0, 0, -1], [0, 1, 0]])  # z up -> y down
        m.rotate(R, center=(0, 0, 0))
        m.translate((0, 1.2, 0))
        pts = np.asarray(m.sample_points_uniformly(60_000).points)
        cams = np.array([[2.0, 1.2 - 1.5, 1.0], [2.5, 1.2 - 1.4, 1.5]])
        cam_up = np.array([0.0, -1.0, 0.1])
        fit = manifest.fit_floor(pts, cams, cam_up)
        np.testing.assert_allclose(fit["up"], [0, -1, 0], atol=1e-3)
        self.assertAlmostEqual(fit["cameraHeightMedianM"], 1.45, places=2)
        T = manifest.eval_transform(fit, cams[0])
        floor_pt = T[:3, :3] @ np.array([1.0, 1.2, 1.0]) + T[:3, 3]
        self.assertAlmostEqual(floor_pt[2], 0.0, places=3)
        first = T[:3, :3] @ cams[0] + T[:3, 3]
        np.testing.assert_allclose(first, [0, 0, 1.5], atol=1e-3)

    def test_obj_polygons_are_fanned_into_triangles(self):
        with tempfile.TemporaryDirectory() as tmp:
            p = Path(tmp) / "q.obj"
            p.write_text("v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nv 0 0 1\nf 1/1 2/2 3/3 4/4\nf -1 1 2\n")
            v, t = meshio.read_obj(p)
            self.assertEqual(len(v), 5)
            self.assertEqual(t.tolist(), [[0, 1, 2], [0, 2, 3], [4, 0, 1]])
            self.assertAlmostEqual(meshio.read_mesh(p).get_surface_area(), 1.5)

    def test_binary_ply_quads_are_all_kept(self):
        # Replica's form: float xyz + extra properties, uint8-counted int quads.
        header = (
            "ply\nformat binary_little_endian 1.0\nelement vertex 6\nproperty float x\nproperty float y\nproperty float z\n"
            "property uchar red\nelement face 2\nproperty list uint8 int vertex_indices\nend_header\n"
        ).encode()
        v = np.zeros(6, np.dtype([("x", "<f4"), ("y", "<f4"), ("z", "<f4"), ("red", "u1")]))
        v["x"], v["y"] = [0, 1, 1, 0, 2, 2], [0, 0, 1, 1, 0, 1]
        f = np.zeros(2, np.dtype([("n", "u1"), ("i", "<i4", (4,))]))
        f["n"], f["i"] = 4, [[0, 1, 2, 3], [1, 4, 5, 2]]
        with tempfile.TemporaryDirectory() as tmp:
            p = Path(tmp) / "q.ply"
            p.write_bytes(header + v.tobytes() + f.tobytes())
            m = meshio.read_mesh(p)
            self.assertEqual(len(m.triangles), 4)
            self.assertAlmostEqual(m.get_surface_area(), 2.0)


@unittest.skipIf(o3d is None, "open3d not installed")
class Geometry(unittest.TestCase):
    def test_summary_of_identical_shifted_and_far_meshes(self):
        plane = o3d.geometry.TriangleMesh.create_box(2.0, 2.0, 0.001)
        b = np.array([[-1, -1, -1], [3, 3, 3.0]])
        gt_scene = geometry.scene_of(plane)
        gt_pts = geometry.sample(plane)
        same = geometry.score_one(plane, gt_scene, gt_pts, b)
        self.assertLess(same["accuracyCm"], 0.1)
        self.assertAlmostEqual(same["fscore5cm"], 1.0, places=3)
        near = geometry.score_one(o3d.geometry.TriangleMesh(plane).translate((0, 0, 0.03)), gt_scene, gt_pts, b)
        self.assertAlmostEqual(near["fscore5cm"], 1.0, places=2)
        self.assertGreater(near["accuracyCm"], 2.5)
        far = geometry.score_one(o3d.geometry.TriangleMesh(plane).translate((0, 0, 0.08)), gt_scene, gt_pts, b)
        self.assertEqual(far["fscore5cm"], 0.0)

    def test_below_bands_top_is_the_summary_under_2_7_m(self):
        # A room with its ceiling at 3.2 m, in bounds reaching above it; the reconstruction has the
        # walls and floor but no ceiling. Below the bands' top it is complete; over all of it, not.
        room = box_room((4.0, 3.0, 3.2))
        b = np.array([[-0.1, -0.1, -0.15], [4.1, 3.1, 3.3]])
        gt_scene = geometry.scene_of(room)
        gt_pts = geometry.sample(room)
        v, t = np.asarray(room.vertices), np.asarray(room.triangles)
        no_ceiling = o3d.geometry.TriangleMesh(room)
        no_ceiling.remove_triangles_by_mask(np.all(np.isclose(v[t][:, :, 2], 3.2), axis=1))
        got = geometry.score_one(no_ceiling, gt_scene, gt_pts, b)
        # The same summary, computed here from the scorer's own pieces over z < 2.7 on both sides.
        rec_pts = geometry.sample(no_ceiling)
        rec_pts = rec_pts[geometry.crop_mask(rec_pts, b)]
        acc_d, comp_d = geometry.distances(gt_scene, rec_pts), geometry.distances(geometry.scene_of(no_ceiling), gt_pts)
        want = geometry.summary(acc_d[rec_pts[:, 2] < 2.7], comp_d[gt_pts[:, 2] < 2.7])
        self.assertEqual(got["belowBandsTop"], {"label": "reported, ungated", "zBelowM": 2.7, **want})
        self.assertEqual(geometry.BANDS_TOP_M, geometry.BANDS_M[-1][1])
        self.assertEqual(got["belowBandsTop"]["groundTruthPoints"], int((gt_pts[:, 2] < 2.7).sum()))
        self.assertLess(got["belowBandsTop"]["groundTruthPoints"], got["groundTruthPoints"])
        self.assertGreater(got["belowBandsTop"]["completionRatio5cm"], 0.999)
        self.assertLess(got["completionRatio5cm"], 0.9)
        # An empty reconstruction: the entry is there too, nothing complete.
        empty = geometry.score_one(o3d.geometry.TriangleMesh(), gt_scene, gt_pts, b)
        self.assertEqual(empty["belowBandsTop"]["groundTruthPoints"], int((gt_pts[:, 2] < 2.7).sum()))
        self.assertEqual((empty["belowBandsTop"]["completionRatio5cm"], empty["belowBandsTop"]["label"]), (0.0, "reported, ungated"))

    def test_hidden_ground_truth_is_not_observed(self):
        # Two parallel walls; the camera sees only the near one.
        near = o3d.geometry.TriangleMesh.create_box(0.01, 4.0, 3.0).translate((1.0, -2.0, -1.5))
        far = o3d.geometry.TriangleMesh.create_box(0.01, 4.0, 3.0).translate((2.0, -2.0, -1.5))
        scene = geometry.scene_of(near + far)
        pts = np.array([[1.0, 0.0, 0.0], [2.0, 0.0, 0.0]])
        T = look_at([0, 0, 0], [1, 0, 0])
        frames = {"frames": [{"T_eval_cam": T.reshape(-1).tolist(), "fx": 100.0, "fy": 100.0, "cx": 50.0, "cy": 50.0, "width": 101, "height": 101}]}
        self.assertEqual(geometry.observed(scene, pts, frames).tolist(), [True, False])

    def test_open3d_fusion_of_rendered_frames_lands_on_the_room(self):
        from PIL import Image

        room = box_room()
        scene = o3d.t.geometry.RaycastingScene()
        scene.add_triangles(o3d.t.geometry.TriangleMesh.from_legacy(room))
        with tempfile.TemporaryDirectory() as tmp:
            frames = []
            for k, yaw in enumerate(np.linspace(0, 2 * math.pi, 12, endpoint=False)):
                c = np.array([2.0, 1.5, 1.2])
                T = look_at(c, c + [math.cos(yaw), math.sin(yaw), -0.3])
                z = render_depth(scene, T, 80, 60, 60.0)
                p = Path(tmp) / f"d{k}.png"
                Image.fromarray((z * 1000).round().astype(np.uint16)).save(p)
                frames.append({"depth": str(p), "depth_scale": 1000.0, "fx": 60.0, "fy": 60.0, "cx": 39.5, "cy": 29.5, "width": 80, "height": 60, "T_eval_cam": T.reshape(-1).tolist()})
            bounds = np.array([[-0.3, -0.3, -0.15], [4.3, 3.3, 2.7]])
            mesh = geometry.fuse_open3d({"frames": frames * 3}, bounds)
            self.assertGreater(len(mesh.triangles), 100)
            res = geometry.score_one(mesh, geometry.scene_of(room), geometry.sample(room)[:1000], bounds)
            self.assertLess(res["accuracyCm"], 2.0, json.dumps(res))


@unittest.skipIf(o3d is None, "open3d not installed")
class Rig(unittest.TestCase):
    RIG = {"mount_m": [0.2, 0.0, 0.275], "tilt_deg": 12.0, "width": 424, "height": 240, "fx": 213.0, "fy": 213.0, "cx": 211.5, "cy": 119.5, "max_depth_m": 3.0, "lidar_height_m": 0.30, "lidar_mount_xy_m": [0.135, 0.0], "lidar_step_deg": 0.72, "lidar_max_range_m": 12.0}

    def test_path_stays_on_free_floor_and_turns_at_waypoints(self):
        import render_rig

        room = box_room((5.0, 3.0, 2.5))
        o3d.utility.random.seed(0)
        pts = np.asarray(room.sample_points_uniformly(400_000).points)
        lo, region = render_rig.free_space(pts, 0.30)
        poses = render_rig.plan(lo, region)
        xy = np.array([p[:2] for p in poses])
        self.assertTrue(np.all(xy[:, 0] > render_rig.PLANNING_RADIUS_M - 0.05) and np.all(xy[:, 0] < 5.0 - render_rig.PLANNING_RADIUS_M + 0.05))
        turns = [p for p in poses if p[3] == "turn"]
        self.assertEqual(len(turns) % 8, 0)
        self.assertGreaterEqual(len(turns) // 8, 4, "a 5 x 3 m room holds several 1 m waypoints")

    def test_robot_camera_is_the_products_mount(self):
        import render_rig

        T = render_rig.camera((1.0, 2.0, math.pi / 2), self.RIG, person=False)
        np.testing.assert_allclose(T[:3, 3], [1.0, 2.2, 0.275], atol=1e-12)
        t = math.radians(12)
        np.testing.assert_allclose(T[:3, 2], [0.0, math.cos(t), math.sin(t)], atol=1e-12)  # optical axis
        np.testing.assert_allclose(T[:3, 0], [1.0, 0.0, 0.0], atol=1e-12)  # image right = robot's right
        P = render_rig.camera((1.0, 2.0, 0.0), self.RIG, person=True)
        self.assertEqual(P[2, 3], render_rig.PERSON_HEIGHT_M)
        np.testing.assert_allclose(P[:3, 2], [1.0, 0.0, 0.0], atol=1e-12)


if __name__ == "__main__":
    unittest.main()
