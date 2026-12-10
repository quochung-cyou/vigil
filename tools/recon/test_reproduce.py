"""reproduce.py: a row is identical only if every output it holds is byte for byte the same.

    python -I tools/recon/test_reproduce.py
"""

from __future__ import annotations

import sys
import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import reproduce  # noqa: E402


def write(d: Path, files: dict[str, bytes]) -> Path:
    d.mkdir(parents=True, exist_ok=True)
    for name, data in files.items():
        (d / name).write_bytes(data)
    return d


class Compare(unittest.TestCase):
    def test_same_bytes_are_same_and_files_the_row_lacks_are_not_compared(self):
        with tempfile.TemporaryDirectory() as t:
            row = write(Path(t) / "row", {"ours_mesh_3cm.ply": b"m", "ours_sitemap.json": b"{}", "ours_run.json": b"1"})
            out = write(Path(t) / "out", {"ours_mesh_3cm.ply": b"m", "ours_sitemap.json": b"{}", "ours_run.json": b"2", "ours_mesh_6cm.ply": b"x"})
            files = reproduce.compare(row, out)
        self.assertEqual(sorted(files), ["ours_mesh_3cm.ply", "ours_sitemap.json"])
        self.assertTrue(all(f["same"] for f in files.values()))

    def test_one_changed_byte_or_a_missing_output_differs(self):
        with tempfile.TemporaryDirectory() as t:
            row = write(Path(t) / "row", {"ours_mesh_3cm.ply": b"mesh", "ours_occupancy.pgm": b"P5"})
            out = write(Path(t) / "out", {"ours_mesh_3cm.ply": b"mesH"})
            files = reproduce.compare(row, out)
        self.assertFalse(files["ours_mesh_3cm.ply"]["same"])
        self.assertEqual((files["ours_occupancy.pgm"]["reproduced"], files["ours_occupancy.pgm"]["same"]), (None, False))


if __name__ == "__main__":
    unittest.main()
