"""Tests of sim_sites.py: the commands it runs and the one-thread environment."""
from __future__ import annotations

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import sim_sites  # noqa: E402


class Commands(unittest.TestCase):
    def test_self_test(self):
        self.assertEqual(sim_sites.self_test(), 0)


if __name__ == "__main__":
    unittest.main()
