"""Tests of morph_check.py's label agreement and verdict (no maps needed)."""
from __future__ import annotations

import sys
import unittest
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parent))

import morph_check  # noqa: E402


class Agreement(unittest.TestCase):
    def test_the_same_rooms_under_other_numbers_agree_fully(self):
        a = np.array([[1, 1, 0, 2], [1, 1, 0, 2]])
        b = np.array([[7, 7, 0, 3], [7, 7, 0, 3]])
        r = morph_check.agreement(a, b)
        self.assertEqual((r["agreement"], r["labels_a"], r["labels_b"], r["pixels"]), (1.0, 2, 2, 6))

    def test_a_room_split_in_two_matches_one_half(self):
        # ours: one room of 4 pixels; theirs: two of 2. One to one, 2 of 4 match.
        a = np.array([[1, 1, 1, 1]])
        b = np.array([[5, 5, 6, 6]])
        self.assertAlmostEqual(morph_check.agreement(a, b)["agreement"], 0.5)

    def test_pixels_only_one_side_labels_count_against(self):
        a = np.array([[1, 1, 0, 0]])
        b = np.array([[2, 2, 2, 0]])
        self.assertAlmostEqual(morph_check.agreement(a, b)["agreement"], 2 / 3)
        self.assertEqual(morph_check.agreement(np.zeros((2, 2)), np.zeros((2, 2)))["agreement"], 1.0)
        with self.assertRaises(ValueError):
            morph_check.agreement(np.zeros((2, 2)), np.zeros((2, 3)))


class Verdict(unittest.TestCase):
    def row(self, agree, p, r):
        return {"agreement": agree, "ours": {"precision_macro": p, "recall_macro": r},
                "official": {"precision_macro": 0.80, "recall_macro": 0.90}}

    def test_the_stated_tolerance(self):
        self.assertEqual(morph_check.verdict(self.row(0.95, 0.815, 0.885)), [])
        self.assertEqual(len(morph_check.verdict(self.row(0.949, 0.80, 0.90))), 1)
        self.assertEqual(len(morph_check.verdict(self.row(0.99, 0.821, 0.90))), 1)
        self.assertEqual(len(morph_check.verdict(self.row(0.99, float("nan"), 0.90))), 1)
        self.assertEqual((morph_check.AGREEMENT_MIN, morph_check.PR_TOL, morph_check.MEAN_TOL), (0.95, 0.02, 0.01))


if __name__ == "__main__":
    unittest.main()
