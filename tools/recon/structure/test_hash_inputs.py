"""Tests of hash_inputs.py."""
from __future__ import annotations

import hashlib
import json
import tempfile
import unittest
from pathlib import Path

import hash_inputs


class HashInputs(unittest.TestCase):
    def test_records_every_input_and_names_the_missing(self):
        with tempfile.TemporaryDirectory() as t:
            t = Path(t)
            for s in ("a", "b"):
                (t / s).mkdir()
                (t / s / "gt.json").write_bytes(s.encode())
            (t / "a" / "map.json").write_bytes(b"m")
            (t / "scans.txt").write_text("a\nb\n")
            (t / "scorer.py").write_bytes(b"code")
            (t / "result.json").write_bytes(b"{}")
            hash_inputs.main(["--scans-file", str(t / "scans.txt"), "--template", f"gt={t}/{{scan}}/gt.json",
                              "--template", f"ours={t}/{{scan}}/map.json", "--file", f"scorer={t / 'scorer.py'}",
                              "--output", str(t / "result.json"), "--out", str(t / "inputs.json")])
            r = json.loads((t / "inputs.json").read_text())
        h = lambda b: hashlib.sha256(b).hexdigest()  # noqa: E731
        self.assertEqual(r["per_scan"]["a"], {"gt": h(b"a"), "ours": h(b"m")})
        self.assertEqual(r["per_scan"]["b"], {"gt": h(b"b"), "ours": None})
        self.assertEqual(r["missing"], {"gt": [], "ours": ["b"]})
        self.assertEqual(r["files"]["scorer"]["sha256"], h(b"code"))
        self.assertEqual(r["files"]["scans_file"]["sha256"], h(b"a\nb\n"))
        self.assertEqual(list(r["outputs"].values()), [h(b"{}")])
        with self.assertRaises(SystemExit):
            hash_inputs.main(["--scans-file", "x", "--template", "gt=/no/placeholder", "--out", "/dev/null"])


if __name__ == "__main__":
    unittest.main()
