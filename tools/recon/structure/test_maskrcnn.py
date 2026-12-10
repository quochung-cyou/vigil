"""Tests of the baseline's pure parts: instance filtering, mask packing, lifting and clustering."""
from __future__ import annotations

import json
import tempfile
import unittest
from pathlib import Path

import numpy as np

import maskrcnn_boxes as mb
import maskrcnn_detect as md
import manifest as mf


class Detect(unittest.TestCase):
    def test_keeps_the_preregistered_classes_above_the_threshold(self):
        names = ["person", "toilet", "sink", "potted plant", "tv"]
        keep = md.keep_instances(names, np.array([0, 1, 2, 3, 4, 1]), np.array([0.9, 0.9, 0.49, 0.5, 0.99, 0.7]))
        self.assertEqual(keep.tolist(), [1, 3, 5])
        self.assertEqual(set(md.COCO_CLASSES), {"toilet", "sink", "potted plant", "bed", "couch", "chair", "dining table"})

    def test_amendment_3_scale_and_stride(self):
        fr = [{"index": i, "height": 192, "width": 256} for i in range(10)]
        self.assertEqual([f["index"] for f in md.select_frames(fr, 3)], [0, 3, 6, 9])
        self.assertEqual([f["index"] for f in md.select_frames(fr, 3, limit=2)], [0, 3])
        self.assertEqual(md.test_height(fr, "native"), 192)
        self.assertIsNone(md.test_height(fr, "800"))
        with self.assertRaises(SystemExit):
            md.test_height(fr + [{"index": 10, "height": 680, "width": 1200}], "native")
        with self.assertRaises(SystemExit):
            md.test_height([{"index": 0, "height": 256, "width": 192}], "native")

    def test_masks_round_trip(self):
        m = np.random.default_rng(1).random((3, 5, 7)) > 0.5
        bits, shape = md.pack_masks(m)
        self.assertTrue(np.array_equal(md.unpack_masks(bits, np.array(shape)), m))


class Boxes(unittest.TestCase):
    def test_two_frames_of_one_object_make_one_box(self):
        from PIL import Image

        with tempfile.TemporaryDirectory() as t:
            t = Path(t)
            # A camera 1 m above the floor looking straight down (OpenCV: z forward = -z eval,
            # x right = +x, y down = -y); a 0.6 x 0.4 m "toilet" top at z = 0.5 (0.5 m away).
            T = np.eye(4)
            T[:3, :3] = np.diag([1.0, -1.0, -1.0])
            T[:3, 3] = [0, 0, 1.0]
            w, h, f = 160, 120, 100.0
            frames = []
            for i, dx in enumerate((0.0, 0.05)):
                Ti = T.copy()
                Ti[0, 3] = dx
                frames.append({"index": i, "t": float(i), "depth": f"d{i}.png", "depth_scale": 1000.0, "rgb": "c.png", "width": w,
                               "height": h, "fx": f, "fy": f, "cx": (w - 1) / 2, "cy": (h - 1) / 2, "T_eval_cam": Ti.ravel().tolist()})
            (t / "manifest.json").write_text(json.dumps({"format": mf.FORMAT, "T_eval_from_dataset": np.eye(4).ravel().tolist(), "frames": frames}))
            (t / "used.json").write_text("[0, 1]")
            (t / "masks").mkdir()
            for fr in frames:
                depth = np.full((h, w), 1000, np.uint16)  # the floor, 1 m below the camera
                u = np.arange(w)[None, :]
                v = np.arange(h)[:, None]
                dx = fr["T_eval_cam"][3]  # row-major: T[0, 3]
                x = (u - fr["cx"]) * 0.5 / f + dx
                y = -(v - fr["cy"]) * 0.5 / f
                top = (np.abs(x) <= 0.3) & (np.abs(y) <= 0.2)
                depth[top] = 500
                Image.fromarray(depth).save(t / fr["depth"])
                bits, shape = md.pack_masks(top[None])
                np.savez_compressed(t / "masks" / f"{fr['index']}.npz", classes=np.array(["toilet"]), scores=np.array([0.8], np.float32),
                                    bits=bits, shape=np.array(shape))
            mb.main(["--manifest", str(t / "manifest.json"), "--frames-used", str(t / "used.json"), "--masks", str(t / "masks"), "--out", str(t / "b.json")])
            out = json.loads((t / "b.json").read_text())
        self.assertEqual(out["format"], mb.FORMAT)
        self.assertEqual(len(out["boxes"]), 1)
        b = out["boxes"][0]
        self.assertEqual((b["kind"], b["coco_class"]), ("Toilet", "toilet"))
        self.assertAlmostEqual(b["score"], 0.8, places=5)
        self.assertAlmostEqual(b["box"]["size"][0], 0.6, delta=0.03)
        self.assertAlmostEqual(b["box"]["size"][1], 0.4, delta=0.03)
        self.assertAlmostEqual(b["box"]["z"][0], 0.5, delta=0.002)
        self.assertEqual(out["every"], 1)

    def test_the_driver_runs_detect_then_boxes_on_the_same_frames(self):
        import argparse

        import maskrcnn_run

        a = argparse.Namespace(det_python="/venv/python", config="c.yaml", weights="w.pkl", scale="native", every=3, threads=2,
                               manifest_template="/m/{scan}/manifest.json", frames_template="/m/{scan}/used.json", out_root="/o")
        det, box, out = maskrcnn_run.commands(a, "room0")
        self.assertEqual(out, Path("/o/room0"))
        self.assertEqual(det[det.index("--scale") + 1], "native")
        self.assertEqual(det[det.index("--every") + 1], "3")
        self.assertEqual(box[box.index("--every") + 1], "3")
        self.assertIn("--resume", det)
        self.assertEqual(det[det.index("--manifest") + 1], "/m/room0/manifest.json")

    def test_dbscan_splits_far_clusters_and_drops_small_ones(self):
        rng = np.random.default_rng(0)
        # Two dense 20 cm cubes (~130 neighbours within 5 cm) 2 m apart, and 10 points: noise.
        a = rng.uniform(0, 0.2, size=(2000, 3))
        b = rng.uniform(0, 0.2, size=(2000, 3)) + [2, 0, 0]
        c = rng.uniform(0, 0.01, size=(10, 3)) + [5, 0, 0]
        lab = mb.clusters(np.vstack([a, b, c]))
        self.assertEqual(set(lab[:2000].tolist()), {lab[0]})
        self.assertGreaterEqual(lab[0], 0)
        self.assertNotEqual(lab[0], lab[2000])
        self.assertTrue(np.all(lab[4000:] == -1))


if __name__ == "__main__":
    unittest.main()
