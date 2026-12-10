"""Tests of the pip-report lock writer."""
from __future__ import annotations

import hashlib
import tempfile
import unittest
from pathlib import Path

import pylock


class Lock(unittest.TestCase):
    def test_hashes_local_dirs_and_unhashed_archives(self):
        with tempfile.TemporaryDirectory() as t:
            whl = Path(t) / "x-1.0-py3-none-any.whl"
            whl.write_bytes(b"wheel bytes")
            report = {"install": [
                {"metadata": {"name": "b", "version": "2"}, "download_info": {"url": "https://h/b.whl", "archive_info": {"hashes": {"sha256": "ab" * 32}}}},
                {"metadata": {"name": "A", "version": "1"}, "download_info": {"url": whl.as_uri(), "archive_info": {}}},
                {"metadata": {"name": "d2", "version": "0.6"}, "download_info": {"url": "file:///src/detectron2", "dir_info": {}}},
            ]}
            lines = pylock.lock_lines(report)
        self.assertEqual(lines[0], f"A==1 --hash=sha256:{hashlib.sha256(b'wheel bytes').hexdigest()}")
        self.assertEqual(lines[1], f"b==2 --hash=sha256:{'ab' * 32}")
        self.assertTrue(lines[2].startswith("# d2==0.6 from file:///src/detectron2"))
        self.assertEqual(pylock.main([]), 2)


if __name__ == "__main__":
    unittest.main()
