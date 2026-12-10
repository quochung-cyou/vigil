"""Self-test of missed_points.py on a made-up room and reconstruction (run as
test_geometry.py's doc says: venv/bin/python -I -m unittest discover -s tools/recon -p 'test_*.py')."""

from __future__ import annotations

import json
import math
import tempfile
import unittest
from pathlib import Path

import numpy as np

try:
    import open3d as o3d
except ImportError:  # the stdlib-only tests elsewhere still run under a bare python
    o3d = None

if o3d is not None:
    import geometry
    import host
    import missed_points
    from test_geometry import look_at

ROOM_M = (2.0, 2.0, 2.5)  # the ground truth: a closed box room, floor at z = 0
CUT_M = 2.0  # the reconstruction: the same floor and walls up to here, no ceiling
TOP_M = 2.3  # the volume's top bound, below the ceiling
CENTRE = (1.0, 1.0, 1.2)


def without_lid(m: "o3d.geometry.TriangleMesh", z: float) -> "o3d.geometry.TriangleMesh":
    """The box with its triangles at height z (its lid) removed."""
    v = np.asarray(m.vertices)
    t = np.asarray(m.triangles)
    m.remove_triangles_by_mask(np.all(np.isclose(v[t][:, :, 2], z), axis=1))
    return m


def frames_looking_around() -> dict:
    """Twelve frames from the room's centre: four headings, each level and 40° down and up."""
    frames = []
    for yaw in (0, 90, 180, 270):
        for pitch in (-40, 0, 40):
            y, p = np.radians(yaw), np.radians(pitch)
            target = np.add(CENTRE, (np.cos(p) * np.cos(y), np.cos(p) * np.sin(y), np.sin(p)))
            T = look_at(CENTRE, target)
            frames.append({"index": len(frames), "T_eval_cam": T.flatten().tolist(), "fx": 200.0, "fy": 200.0, "cx": 159.5, "cy": 119.5,
                           "width": 320, "height": 240, "depth": "unused.png", "depth_scale": 1000.0})
    return {"format": "vigil-recon-frames/1", "T_eval_from_dataset": np.eye(4).flatten().tolist(), "frames": frames}


@unittest.skipIf(o3d is None, "open3d not installed")
class MissedPoints(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.tmp = tempfile.TemporaryDirectory()
        d = cls.row = Path(cls.tmp.name) / "row"
        d.mkdir()
        cls.gt_path = Path(cls.tmp.name) / "gt.ply"
        geometry.write_mesh(cls.gt_path, o3d.geometry.TriangleMesh.create_box(*ROOM_M))
        geometry.write_mesh(d / "ours_mesh_3cm.ply", without_lid(o3d.geometry.TriangleMesh.create_box(ROOM_M[0], ROOM_M[1], CUT_M), CUT_M))
        cls.frames = frames_looking_around()
        (d / "frames_used.json").write_text(json.dumps(cls.frames))
        cls.run_record = {"boundsM": [-0.1, -0.1, -0.15, ROOM_M[0] + 0.1, ROOM_M[1] + 0.1, TOP_M], "voxelM": 0.03}
        (d / "ours_run.json").write_text(json.dumps(cls.run_record))
        # The real scorer's metrics, as run.py records them.
        metrics = geometry.score(cls.frames, cls.run_record, cls.gt_path, [d / "ours_mesh_3cm.ply"], None)
        (d / "metrics.json").write_text(json.dumps(metrics))
        cls.out = Path(cls.tmp.name) / "missed.json"
        missed_points.main(["--row", str(d), "--gt", str(cls.gt_path), "--out", str(cls.out)])
        cls.res = json.loads(cls.out.read_text())
        cls.out_aside = Path(cls.tmp.name) / "missed-aside.json"
        missed_points.main(["--row", str(d), "--gt", str(cls.gt_path), "--out", str(cls.out_aside), "--set-aside-top-layer"])
        cls.res_aside = json.loads(cls.out_aside.read_text())

    @classmethod
    def tearDownClass(cls):
        cls.tmp.cleanup()

    def test_points_and_distances_are_the_scorers(self):
        c = self.res["checksAgainstMetrics"]
        self.assertTrue(c["matchesMetrics"], c)
        self.assertEqual(c["groundTruthObserved"][0], c["groundTruthObserved"][1])
        self.assertTrue(c["groundTruthAsScored"])
        # The per-frame loop gives exactly observed's mask.
        gt = geometry.read_mesh(self.gt_path, geometry.matrix(self.frames["T_eval_from_dataset"]))
        scene = geometry.scene_of(gt)
        pts = geometry.sample(gt)
        pts = pts[geometry.crop_mask(pts, geometry.bounds_of(self.run_record))]
        np.testing.assert_array_equal(missed_points.first_observer(scene, pts, self.frames) >= 0, geometry.observed(scene, pts, self.frames))

    def test_the_misses_are_the_walls_above_the_cut(self):
        r = self.res
        self.assertGreater(r["missedPoints"], 1000)
        self.assertEqual(r["missed"]["points"] + r["notMissed"]["points"], r["observedPoints"])
        # A wall point at height z is z - CUT_M from the reconstruction's top edge: missed from 5 cm above it.
        h = r["missed"]["heightHistogram"]
        below = [c for lo, c in zip(h["edgesM"], h["counts"]) if lo < CUT_M]
        self.assertEqual(sum(below), 0, h)
        self.assertEqual(r["missed"]["normals"]["sideFacing"], r["missedPoints"])
        self.assertGreaterEqual(r["missed"]["distanceM"]["percentiles"]["50"], 0.05)
        self.assertLess(r["notMissed"]["distanceM"]["max"], 0.05)
        # The floor is seen from above, and nothing seen from below is scored (the ceiling is past the top bound).
        self.assertGreater(r["notMissed"]["normals"]["upFacing"], 1000)
        self.assertEqual(r["notMissed"]["normals"]["downFacing"] + r["missed"]["normals"]["downFacing"], 0)
        self.assertEqual(r["missed"]["outsideBounds"] + r["notMissed"]["outsideBounds"], 0)
        self.assertLess(r["maxDistanceToOwnFaceM"], 1e-4)
        self.assertGreater(r["bands"]["1.5-2.7"]["missed"], 0)
        self.assertEqual(r["bands"]["0.0-0.5"]["missed"], 0)

    def test_the_crop_removes_the_seen_ceiling_and_says_so(self):
        o = self.res["outsideBoundsNotScored"]
        self.assertGreater(o["bySide"]["aboveTop"]["observed"], 1000)
        self.assertGreater(o["observedAboveTopHeightM"]["min"], TOP_M)
        self.assertAlmostEqual(o["observedAboveTopHeightM"]["max"], ROOM_M[2], places=4)
        self.assertEqual(o["bySide"]["belowBottom"]["points"], 0)

    def test_normals_face_the_observing_camera_whatever_the_winding(self):
        probe = np.array([[1.0, 1.0, 0.0], [1.0, 1.0, ROOM_M[2]], [0.0, 1.0, 1.0], [1.0, 2.0, 1.5]])
        cams = np.tile(CENTRE, (len(probe), 1))
        for flip in (False, True):
            m = o3d.geometry.TriangleMesh.create_box(*ROOM_M)
            if flip:
                m.triangles = o3d.utility.Vector3iVector(np.asarray(m.triangles)[:, ::-1].copy())
            _, angle, on_face = missed_points.facing_normals(geometry.scene_of(m), probe, cams)
            np.testing.assert_allclose(angle, [0.0, 180.0, 90.0, 90.0], atol=1e-6)
            self.assertEqual(missed_points.facing_class(angle).tolist(), [0, 1, 2, 2])
            self.assertLess(on_face.max(), 1e-6)

    def test_the_largest_misses_come_first_and_the_inputs_are_named(self):
        top = self.res["largestMisses"]
        self.assertEqual(len(top), missed_points.TOP_N)
        dist = [t["distanceM"] for t in top]
        self.assertEqual(dist, sorted(dist, reverse=True))
        self.assertAlmostEqual(dist[0], self.res["missed"]["distanceM"]["max"])
        self.assertTrue(all(t["xyzM"][2] > CUT_M and t["insideBounds"] for t in top))
        for p in ["frames_used.json", "ours_run.json", "ours_mesh_3cm.ply", "metrics.json"]:
            self.assertEqual(self.res["inputs"][str(self.row / p)], missed_points.sha256(self.row / p))
        self.assertEqual(self.res["inputs"][str(self.gt_path)], missed_points.sha256(self.gt_path))
        with self.assertRaises(SystemExit):
            missed_points.main(["--row", str(self.row), "--gt", str(self.gt_path), "--out", str(self.out)])

    def test_the_output_records_the_checkouts_commit(self):
        root = Path(missed_points.__file__).resolve().parent.parent.parent
        self.assertEqual(self.res["code"], host.code_state(root))

    def test_the_top_band_is_counted_in_5_mm_bins(self):
        edges = missed_points.fine_edges()
        self.assertEqual(len(edges), 21)
        self.assertEqual((edges[0], edges[1], edges[-1]), (2.6, 2.605, 2.7))
        # Outside the band: not counted; 2.7 itself: the last bin.
        counts = missed_points.fine_histogram(np.array([2.59, 2.6, 2.6049, 2.605, 2.6999, 2.7, 2.71]))
        self.assertEqual((counts[0], counts[1], counts[-1], sum(counts)), (2, 1, 2, 5))
        fine = self.res["topBandFine"]
        self.assertEqual((fine["rangeM"], fine["binM"], fine["edgesM"]), ([2.6, 2.7], 0.005, edges))
        # The made-up volume ends at TOP_M, below the band: nothing scored lies in it.
        self.assertEqual((len(fine["missed"]), sum(fine["missed"]), sum(fine["notMissed"])), (20, 0, 0))

    def test_the_top_layer_is_derived_as_tsdf_new_does(self):
        def rust(z0, z1, v):
            # vigil-mapping tsdf.rs: n = ((max[2] - min[2]) / voxel).ceil() (:236); centre = origin + (k + 0.5) * voxel (:272).
            n = math.ceil((z1 - z0) / v)
            return n, z0 + ((n - 1) + 0.5) * v

        # The real rows' grid (Z_RANGE_M, 3 cm): a whole division, 95 layers, the top centre 1.5 cm under 2.7.
        # A division that leaves 0.67 of a voxel: 82 layers, the top centre 0.5 cm under the bound.
        # One that leaves 0.29: the top centre lies 1.5 cm above the bound, so nothing is set aside.
        for (z0, z1, v), (nz, lo) in [((-0.15, 2.7, 0.03), (95, 2.685)), ((-0.15, 2.3, 0.03), (82, 2.295)), ((0.0, 1.0, 0.07), (15, 1.015))]:
            got = missed_points.top_layer_interval({"boundsM": [0, 0, z0, 1, 1, z1], "voxelM": v})
            self.assertEqual((got["nZ"], got["intervalM"]), (rust(z0, z1, v)[0], [rust(z0, z1, v)[1], z1]))
            self.assertEqual(got["nZ"], nz)
            self.assertAlmostEqual(got["intervalM"][0], lo, places=12)
            self.assertEqual(got["fields"], {"boundsM[2]": z0, "boundsM[5]": z1, "voxelM": v})
        empty = missed_points.set_aside(np.array([0.1, 0.2]), np.array([0.5, 1.0]), np.array([False, False]), [1.015, 1.0], None)
        self.assertEqual((empty["pointsSetAside"], empty["pointsKept"]), (0, 2))

    def test_the_set_aside_completion_is_the_scorers_over_the_rest(self):
        self.assertNotIn("setAsideTopLayer", self.res)
        s = self.res_aside["setAsideTopLayer"]
        self.assertEqual(s["label"], "reported, decides nothing")
        lo, hi = s["intervalM"]
        self.assertEqual((s["nZ"], hi), (82, TOP_M))
        self.assertAlmostEqual(lo, 2.295, places=12)
        # Everything else in the output is the run without the option.
        self.assertEqual({k: v for k, v in self.res_aside.items() if k not in ("setAsideTopLayer", "seconds", "inputs")},
                         {k: v for k, v in self.res.items() if k not in ("seconds", "inputs")})
        # The scorer's own points and distances, with the interval removed.
        gt = geometry.read_mesh(self.gt_path, geometry.matrix(self.frames["T_eval_from_dataset"]))
        scene = geometry.scene_of(gt)
        pts = geometry.sample(gt)
        pts = pts[geometry.crop_mask(pts, geometry.bounds_of(self.run_record))]
        pts = pts[geometry.observed(scene, pts, self.frames)]
        d = geometry.distances(geometry.scene_of(geometry.read_mesh(self.row / "ours_mesh_3cm.ply")), pts)
        out = (pts[:, 2] >= lo) & (pts[:, 2] <= hi)
        self.assertGreater(out.sum(), 0)
        self.assertEqual((s["pointsSetAside"], s["pointsKept"], s["missedSetAside"]), (int(out.sum()), int((~out).sum()), int(out.sum())))
        self.assertTrue(missed_points.same(s["completionCm"], float(d[~out].mean() * 100)))
        self.assertLess(s["completionCm"], s["recordedCompletionCm"])
        self.assertTrue(missed_points.same(s["recordedCompletionCm"], self.res["checksAgainstMetrics"]["completionCm"][1]))
        band = s["bands"]["1.5-2.7"]
        g = (~out) & (pts[:, 2] >= 1.5) & (pts[:, 2] < 2.7)
        self.assertTrue(missed_points.same(band["completionCm"], float(d[g].mean() * 100)))
        self.assertEqual(band["pointsSetAside"], int(out.sum()))
        self.assertIsNotNone(band["recordedCompletionCm"])

    def test_each_point_is_given_its_nearest_bounds_face(self):
        b = np.array([[0.0, 0.0, 0.0], [2.0, 2.0, 3.0]])
        p = np.array([[0.5, 1.0, 1.0], [1.9, 1.0, 1.0], [1.0, 0.02, 1.0], [1.0, 1.99, 1.0], [1.0, 1.0, 0.01], [1.0, 1.0, 2.95]])
        face, margin = missed_points.nearest_face(p, b)
        self.assertEqual([missed_points.FACES[k] for k in face], ["x-", "x+", "y-", "y+", "z-", "z+"])
        np.testing.assert_allclose(margin, [0.5, 0.1, 0.02, 0.01, 0.01, 0.05], atol=1e-12)

    def test_the_bounds_margins_and_the_xy_map_count_every_point(self):
        r = self.res
        m = r["boundsMargin"]
        self.assertEqual((m["label"], m["faces"]), ("reported, decides nothing", ["x-", "x+", "y-", "y+", "z-", "z+"]))
        for group, total in (("missed", r["missedPoints"]), ("notMissed", r["observedPoints"] - r["missedPoints"])):
            self.assertEqual(sum(f["points"] for f in m[group]["all"].values()), total)
            self.assertEqual(sum(sum(f["marginCounts"]) for f in m[group]["all"].values()), total)
            for band, n in r["bands"].items():
                want = n["missed"] if group == "missed" else n["points"] - n["missed"]
                self.assertEqual(sum(f["points"] for f in m[group][band].values()), want, (group, band))
        # The misses are wall points 2.05-2.3 m up: each is 0.1 m from an x or y face (the walls stand
        # 0.1 m inside the box), or nearer the 2.3 m top. None is nearer the floor's face, none farther than 0.25 m.
        miss = m["missed"]["all"]
        self.assertEqual(miss["z-"]["points"], 0)
        self.assertGreater(miss["z+"]["points"], 0)
        edges = m["marginEdgesM"]
        far = [i for i, e in enumerate(edges[:-1]) if e >= 0.3]
        self.assertEqual(sum(f["marginCounts"][i] for f in miss.values() for i in far), 0)
        # The x/y map: 0.5 m cells over the 2.2 m box, 5 x 5; every point once; misses only in the cells along the walls.
        xy = r["xyMap"]
        self.assertEqual((xy["label"], xy["cellM"], xy["nx"], xy["ny"], xy["originM"]), ("reported, decides nothing", 0.5, 5, 5, [-0.1, -0.1]))
        allb = xy["bands"]["all"]
        self.assertEqual(sum(map(sum, allb["missed"])), r["missedPoints"])
        self.assertEqual(sum(map(sum, allb["observed"])), r["observedPoints"])
        self.assertEqual(sum(allb["missed"][j][i] for j in range(1, 4) for i in range(1, 4)), 0)
        for band, n in r["bands"].items():
            self.assertEqual(sum(map(sum, xy["bands"][band]["missed"])), n["missed"])


if __name__ == "__main__":
    unittest.main()
