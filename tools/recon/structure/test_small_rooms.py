"""small_rooms.py: the plans are drawn to size, and the outcome rules read labels as stated.

    python -I tools/recon/structure/test_small_rooms.py
"""

from __future__ import annotations

import sys
import unittest
from pathlib import Path

import numpy as np

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import small_rooms as sr  # noqa: E402


class Plan(unittest.TestCase):
    def test_rooms_and_door_are_drawn_to_size(self):
        img, large, small, far = sr.plan(3.0, 3.0, 1.6, 1.2, 0.80)
        self.assertIsNone(far)
        self.assertEqual(large.sum(), sr.px(3.0) * sr.px(3.0))
        self.assertEqual(small.sum(), sr.px(1.6) * sr.px(1.2))
        self.assertTrue((img[large | small] == sr.FREE).all())
        # free cells outside both rooms: exactly the door, clear width x wall thickness
        door = (img == sr.FREE) & ~large & ~small
        self.assertEqual(door.sum(), sr.px(0.80) * sr.px(sr.INNER_WALL))
        rows = np.where(door.any(axis=1))[0]
        self.assertEqual(len(rows), sr.px(0.80))
        # the door lies within the span both rooms share, so each side opens onto floor
        self.assertTrue(small[rows].any(axis=1).all() and large[rows].any(axis=1).all())

    def test_in_a_flat_the_neighbour_opens_onto_the_room_beyond(self):
        img, large, small, far = sr.plan(1.1, 4.0, 1.6, 1.5, 0.80, beyond=(4.0, 3.6))
        self.assertEqual(far.sum(), sr.px(4.0) * sr.px(3.6))
        self.assertFalse((far & large).any() or (far & small).any())
        doors = (img == sr.FREE) & ~large & ~small & ~far
        self.assertEqual(doors.sum(), (sr.px(0.80) + sr.px(sr.BEYOND_DOOR)) * sr.px(sr.INNER_WALL))
        lab = np.zeros(img.shape, np.uint16)
        lab[large], lab[small], lab[far] = 1, 2, 2
        self.assertEqual(sr.outcome(lab, large, small, far)["outcome"], "merged")  # merged with the room beyond

    def test_a_door_that_does_not_fit_the_shared_span_is_no_plan(self):
        self.assertIsNone(sr.plan(3.0, 3.0, 0.80, 1.2, 0.80))
        self.assertIsNotNone(sr.plan(3.0, 3.0, 0.90, 1.2, 0.80))


class Outcome(unittest.TestCase):
    def setUp(self):
        self.large = np.zeros((4, 8), bool)
        self.large[:, :4] = True
        self.small = np.zeros((4, 8), bool)
        self.small[:, 5:] = True

    def labels(self, left: int, right: int) -> np.ndarray:
        lab = np.zeros((4, 8), np.uint16)
        lab[:, :4], lab[:, 5:] = left, right
        return lab

    def test_separate_merged_unlabelled(self):
        self.assertEqual(sr.outcome(self.labels(1, 2), self.large, self.small)["outcome"], "separate")
        self.assertEqual(sr.outcome(self.labels(1, 1), self.large, self.small)["outcome"], "merged")
        self.assertEqual(sr.outcome(self.labels(1, 0), self.large, self.small)["outcome"], "unlabelled")

    def test_a_label_covering_under_half_the_room_is_other(self):
        lab = self.labels(1, 0)
        lab[0, 5], lab[1, 5], lab[2, 5] = 2, 3, 4  # the 12 small-room cells hold six room labels
        lab[3, 5:], lab[0:3, 6] = 5, 6
        lab[0:3, 7] = 7
        # the majority label (5, with 3 of the 12 cells) covers a quarter of the room
        self.assertEqual(sr.outcome(lab, self.large, self.small)["outcome"], "other")

    def test_the_summary_finds_the_width_from_which_every_wider_plan_separates(self):
        name = sr.NEIGHBOURS[0][0]
        rows = [{"neighbour": name, "door": 0.80, "depth": 1.0, "width": w, "outcome": o}
                for w, o in ((0.9, "merged"), (1.0, "separate"), (1.1, "merged"), (1.2, "separate"), (1.3, "separate"))]
        s = sr.summary(rows)[f"{name}; door 0.80 m; depth 1.0 m"]
        self.assertEqual((s["smallestSeparated"], s["separatedFromWidthOn"]), (1.0, 1.2))


if __name__ == "__main__":
    unittest.main()
