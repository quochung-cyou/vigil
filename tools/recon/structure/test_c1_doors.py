"""Tests of c1_doors.py: the frame change, the matching, and the grid's image and start cell."""
from __future__ import annotations

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import c1_doors  # noqa: E402


class C1Doors(unittest.TestCase):
    def test_self_test(self):
        self.assertEqual(c1_doors.self_test(), 0)


if __name__ == "__main__":
    unittest.main()
