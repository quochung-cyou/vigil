"""Tests of the ARKitScenes ground truth (Amendment 1) and the polygon footprints it needs."""
from __future__ import annotations

import json
import math
import tempfile
import unittest
from pathlib import Path

import numpy as np

import boxes
import gt_arkit
import manifest as mf


def ann_box(label, centre, lengths, yaw):
    c, s = math.cos(yaw), math.sin(yaw)
    # normalizedAxes rows are the box's axes (compute_box_3d takes rotmat^T @ local).
    R = [c, s, 0, -s, c, 0, 0, 0, 1]
    return {"uid": f"u-{label}", "label": label, "segments": {"obbAligned": {"centroid": centre, "axesLengths": lengths, "normalizedAxes": R}}}


def write_manifest(d: Path, pose=0.001):
    d.mkdir(parents=True, exist_ok=True)
    T = np.eye(4)
    T[2, 3] = 0.5  # the scan's floor at z = -0.5
    (d / "manifest.json").write_text(json.dumps({"format": mf.FORMAT, "T_eval_from_dataset": T.ravel().tolist(), "frames": [], "poseCheckMedianM": pose}))
    return d / "manifest.json"


class ArkitGt(unittest.TestCase):
    def test_official_corners_and_footprints(self):
        # compute_box_3d with the identity: corners at +-l/2, +-h/2, +-w/2 of size (l, h, w).
        c = gt_arkit.compute_box_3d([2.0, 1.0, 0.5], np.array([1.0, 2.0, 3.0]), np.eye(3))
        self.assertTrue(np.allclose(c.min(axis=0), [0.0, 1.5, 2.75]) and np.allclose(c.max(axis=0), [2.0, 2.5, 3.25]))
        self.assertTrue(np.allclose(c[0], [2.0, 2.5, 3.25]))

    def test_scan_boxes_kinds_bathroom_and_sides(self):
        ann = {"skipped": False, "data": [
            ann_box("toilet", [0.0, 0.0, -0.1], [0.4, 0.7, 0.8], 0.3),
            ann_box("tv monitor", [2.0, 0.0, 0.5], [1.0, 0.1, 0.6], 0.0),
            ann_box("plant", [3.0, 0.0, 0.0], [0.4, 0.4, 1.0], 0.0),
        ]}
        with tempfile.TemporaryDirectory() as t:
            t = Path(t)
            gt = gt_arkit.scan_gt(ann, mf.load(write_manifest(t / "a")), "41069021")
        self.assertTrue(gt["bathroom"])
        self.assertEqual(gt["unknown_labels"], ["plant"])
        self.assertEqual(gt["classes_found"], {"toilet": 1, "tv_monitor": 1})
        toilet, tv = gt["instances"]
        self.assertEqual((toilet["kind"], toilet["no_product_kind"]), ("Toilet", False))
        self.assertEqual((tv["kind"], tv["no_product_kind"]), (None, True))
        b = toilet["box"]
        self.assertAlmostEqual(boxes.polygon_area(np.array(b["footprint"])), 0.28, places=9)
        self.assertTrue(np.allclose(b["z"], [0.0, 0.8]))
        self.assertAlmostEqual(toilet["long"], 0.7)
        self.assertAlmostEqual(toilet["short"], 0.4)
        self.assertAlmostEqual(toilet["height"], 0.8)
        self.assertAlmostEqual(toilet["vertical_axis_cos"], 1.0)
        # The footprint polygon and the rectangle give one IoU with a copy of the box.
        self.assertAlmostEqual(boxes.iou3d(b, {k: v for k, v in b.items() if k != "footprint"}), 1.0, places=9)

    def test_left_out_scans(self):
        ann = {"data": [ann_box("sink", [0, 0, 0], [0.5, 0.4, 0.2], 0.0)]}
        with tempfile.TemporaryDirectory() as t:
            t = Path(t)
            bad = gt_arkit.scan_gt(ann, mf.load(write_manifest(t / "b", pose=0.05)), "x")
            none = gt_arkit.scan_gt(ann, None, "y")
        self.assertIn("pose check", bad["left_out"])
        self.assertEqual(bad["instances"], [])
        self.assertFalse(bad["bathroom"])
        self.assertEqual(none["left_out"], "no manifest")

    def test_all_reads_the_validation_fold(self):
        with tempfile.TemporaryDirectory() as t:
            t = Path(t)
            (t / "meta.csv").write_text("video_id,visit_id,sky_direction,fold\n7,NA,Up,Training\n12,NA,Up,Validation\n9,NA,Up,Validation\n")
            (t / "ann").mkdir()
            for i in ("9", "12"):
                (t / "ann" / f"{i}_3dod_annotation.json").write_text(json.dumps({"data": [ann_box("bed", [0, 0, 0], [2, 1.5, 0.6], 0.0)]}))
            write_manifest(t / "man" / "9")
            gt_arkit.main(["all", "--annotations", str(t / "ann"), "--metadata", str(t / "meta.csv"), "--manifests", str(t / "man"), "--out", str(t / "out")])
            s = json.loads((t / "out" / "summary.json").read_text())
        self.assertEqual(s["scans"], 2)
        self.assertEqual(s["left_out"], {"12": "no manifest"})
        self.assertEqual(s["kind_counts"], {"Bed": 2})
        # A run's excluded.json names the scan, the ground truth's own reason kept beside it.
        with tempfile.TemporaryDirectory() as t:
            t = Path(t)
            (t / "meta.csv").write_text("video_id,visit_id,sky_direction,fold\n9,NA,Up,Validation\n")
            (t / "ann").mkdir()
            (t / "ann" / "9_3dod_annotation.json").write_text(json.dumps({"data": [ann_box("bed", [0, 0, 0], [2, 1.5, 0.6], 0.0)]}))
            write_manifest(t / "man" / "9")
            (t / "runs" / "9" / "gt" / "keyframes").mkdir(parents=True)
            (t / "runs" / "9" / "gt" / "keyframes" / "excluded.json").write_text(json.dumps({"rule": "r", "reason": "no plane"}))
            gt_arkit.main(["all", "--annotations", str(t / "ann"), "--metadata", str(t / "meta.csv"), "--manifests", str(t / "man"),
                           "--out", str(t / "out"), "--runs", str(t / "runs")])
            gt = json.loads((t / "out" / "9" / "gt.json").read_text())
            s = json.loads((t / "out" / "summary.json").read_text())
        self.assertTrue(gt["left_out"].startswith("excluded.json: ") and "no plane" in gt["left_out"])
        self.assertIsNone(gt["left_out_by_ground_truth"])
        self.assertEqual(gt["instances"], [])
        self.assertEqual(list(s["left_out"]), ["9"])
        with tempfile.TemporaryDirectory() as t:
            (Path(t) / "m.csv").write_text("video_id,visit_id,sky_direction,fold\n12,NA,Up,Validation\n9,NA,Up,Validation\n")
            self.assertEqual(gt_arkit.validation_ids(Path(t) / "m.csv"), ["9", "12"])  # ascending video id

    def test_convex_hull_is_counter_clockwise(self):
        h = boxes.convex_hull_ccw(np.array([[0, 0], [0, 1], [1, 1], [1, 0], [0.5, 0.5]]))
        self.assertEqual(len(h), 4)
        x, y = h[:, 0], h[:, 1]
        self.assertGreater(np.dot(x, np.roll(y, -1)) - np.dot(y, np.roll(x, -1)), 0)


if __name__ == "__main__":
    unittest.main()
