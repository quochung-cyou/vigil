"""Tests of sim_doors.py: the per-site door and room summary."""
from __future__ import annotations

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import sim_doors  # noqa: E402


class SimDoors(unittest.TestCase):
    def test_self_test(self):
        self.assertEqual(sim_doors.self_test(), 0)


if __name__ == "__main__":
    unittest.main()
