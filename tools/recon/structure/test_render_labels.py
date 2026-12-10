"""Tests of render_labels.py (no maps needed)."""
from __future__ import annotations

import sys
import tempfile
import unittest
from pathlib import Path

import numpy as np
from PIL import Image

sys.path.insert(0, str(Path(__file__).resolve().parent))

import pnm  # noqa: E402
import render_labels  # noqa: E402


class Render(unittest.TestCase):
    def test_labels_get_one_colour_each_and_the_map_shows_through(self):
        labels = np.array([[0, 1, 1], [0, 2, 0]], np.uint16)
        free = np.array([[True, True, True], [False, True, True]])
        rgb = render_labels.labels_rgb(labels, free)
        self.assertEqual(tuple(rgb[0, 0]), (255, 255, 255))  # free, no room
        self.assertEqual(tuple(rgb[1, 0]), (0, 0, 0))  # obstacle
        self.assertEqual(tuple(rgb[0, 1]), tuple(rgb[0, 2]))
        self.assertNotEqual(tuple(rgb[0, 1]), tuple(rgb[1, 1]))
        self.assertEqual(tuple(rgb[0, 1]), render_labels.label_colour(1))
        for k in range(1, 200):
            c = render_labels.label_colour(k)
            self.assertTrue(all(40 <= v <= 219 for v in c), (k, c))

    def test_stage_codes_and_crop_and_scale(self):
        s = np.array([[0, 255, 50], [100, 150, 200], [7, 7, 7]], np.uint8)
        rgb = render_labels.stages_rgb(s)
        self.assertEqual(tuple(rgb[0, 2]), render_labels.STAGE_COLOURS[50])
        self.assertEqual(tuple(rgb[2, 0]), (128, 128, 128))
        out = render_labels.crop_scale(rgb, (1, 0, 3, 2), 3)
        self.assertEqual(out.shape, (6, 6, 3))
        self.assertEqual(tuple(out[0, 0]), (255, 255, 255))
        with self.assertRaises(ValueError):
            render_labels.parse_crop("3,0,1,2")
        self.assertEqual(render_labels.stages_ascii(s, None), "#.x\noNC\n???")
        self.assertEqual(render_labels.stages_ascii(s, (1, 1, 3, 2)), "NC")

    def test_the_command_writes_a_png(self):
        with tempfile.TemporaryDirectory() as d:
            src, dst = Path(d) / "l.pgm", Path(d) / "l.png"
            src.write_bytes(pnm.encode(np.array([[0, 300], [300, 1]], np.uint16)))
            self.assertEqual(render_labels.main(["labels", str(src), str(dst), "--scale", "2"]), 0)
            self.assertEqual(Image.open(dst).size, (4, 4))


if __name__ == "__main__":
    unittest.main()
