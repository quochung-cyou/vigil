"""Self-test of arms.py (no models, no data): run with `arms.py --check` in the arms venv."""

import io
import json
import tempfile
import unittest
import zipfile
from pathlib import Path

import numpy as np

import arms


class Fetch(unittest.TestCase):
    def test_zip_member_outside_is_refused(self):
        with tempfile.TemporaryDirectory() as d:
            z = Path(d) / "bad.zip"
            with zipfile.ZipFile(z, "w") as w:
                w.writestr("../escape.txt", "x")
            with self.assertRaises(SystemExit):
                arms.safe_extract(z, Path(d) / "x")
            self.assertFalse((Path(d) / "escape.txt").exists())

    def test_models_json_uses_official_hosts_only(self):
        spec = json.loads(arms.MODELS_JSON.read_text())["files"]
        hosts = {f["url"].split("/")[2] for f in spec.values()}
        self.assertEqual(hosts, {"download.openmmlab.com", "download.pytorch.org", "storage.googleapis.com"})
        self.assertTrue(all(f["url"].startswith("https://") for f in spec.values()))

    def test_every_file_is_pinned(self):
        for name, f in json.loads(arms.MODELS_JSON.read_text())["files"].items():
            pin = f["sha256"] or ""
            self.assertTrue(len(pin) == 64 and all(c in "0123456789abcdef" for c in pin), name)


class Frames(unittest.TestCase):
    def test_whole_frames_only(self):
        with tempfile.TemporaryDirectory() as d:
            p = Path(d) / "f.u8"
            p.write_bytes(bytes(arms.W * arms.H * 3))
            self.assertEqual(arms.read_frames(p, None).shape, (3, arms.H, arms.W))
            self.assertEqual(arms.read_frames(p, 2).shape, (2, arms.H, arms.W))
            p.write_bytes(bytes(arms.W * arms.H + 1))
            with self.assertRaises(SystemExit):
                arms.read_frames(p, None)

    def test_grey_to_three_equal_channels(self):
        g = np.arange(arms.W * arms.H, dtype=np.uint32).reshape(arms.H, arms.W).astype(np.uint8)
        rgb = arms.to_rgb(g)
        self.assertEqual(rgb.shape, (arms.H, arms.W, 3))
        self.assertTrue((rgb[:, :, 0] == g).all() and (rgb[:, :, 2] == g).all())


class Detector(unittest.TestCase):
    def test_preprocess_pads_the_product_frame(self):
        g = np.full((arms.H, arms.W), 200, np.uint8)
        x, s = arms.det_preprocess(arms.to_rgb(g))
        self.assertEqual((x.shape, s), ((1, 3, arms.DET_SIZE, arms.DET_SIZE), 1.0))
        # Image rows hold the grey level, the padding below holds 114, per channel normalised.
        self.assertAlmostEqual(float(x[0, 0, 0, 0]), (200 - arms.DET_MEAN[0]) / arms.DET_STD[0], places=4)
        self.assertAlmostEqual(float(x[0, 2, arms.H, 0]), (114 - arms.DET_MEAN[2]) / arms.DET_STD[2], places=4)

    def test_postprocess_keeps_people_best_first(self):
        dets = np.array([[[10, 10, 50, 90, 0.3], [0, 0, 400, 10, 0.9], [5, 5, 20, 20, 0.01], [1, 1, 2, 2, 0.95]]], np.float32)
        labels = np.array([[0, 0, 0, 3]])
        out = arms.det_postprocess(dets, labels, 1.0, arms.W, arms.H)
        self.assertEqual([round(sc, 2) for sc, _ in out], [0.9, 0.3])  # not the low score, not the non-person
        self.assertEqual(out[0][1], [0.0, 0.0, float(arms.W), 10.0])  # clipped to the frame


class Pose(unittest.TestCase):
    def test_center_scale_has_the_model_aspect(self):
        c, s = arms.pose_center_scale([10, 20, 50, 140])
        self.assertEqual(list(c), [30.0, 80.0])
        self.assertAlmostEqual(float(s[0] / s[1]), arms.POSE_W / arms.POSE_H)
        self.assertAlmostEqual(float(s[1]), 120 * arms.POSE_PADDING)

    def test_warp_and_decode_are_inverse(self):
        c, s = arms.pose_center_scale([100, 40, 140, 160])
        m = arms.pose_warp(c, s)
        frame_pt = np.array([118.0, 75.0, 1.0])
        u = m @ frame_pt  # where the point lands in the model input
        k = 17
        sx = np.full((k, int(arms.POSE_W * arms.SIMCC_SPLIT)), -1.0, np.float32)
        sy = np.full((k, int(arms.POSE_H * arms.SIMCC_SPLIT)), -1.0, np.float32)
        sx[:, int(round(u[0] * arms.SIMCC_SPLIT))] = 0.8
        sy[:, int(round(u[1] * arms.SIMCC_SPLIT))] = 0.6
        sx[3], sy[3] = -0.2, -0.1  # a joint whose maxima are <= 0: absent
        kps = arms.simcc_decode(sx, sy, c, s)
        self.assertIsNone(kps[3])
        x, y, v = kps[0]
        self.assertAlmostEqual(v, 0.6, places=6)  # the smaller maximum
        self.assertLess(abs(x - 118.0), 0.5 * float(s[0]) / arms.POSE_W + 1e-3)
        self.assertLess(abs(y - 75.0), 0.5 * float(s[1]) / arms.POSE_H + 1e-3)

    def test_output_line_is_json(self):
        line = {"i": 0, "ms": 1.0, "people": [{"score": 0.9, "bbox": [0, 0, 1, 1], "keypoints": [None, [1.0, 2.0, 0.5]]}]}
        self.assertEqual(json.loads(json.dumps(line)), line)


if __name__ == "__main__":
    unittest.main()
