"""Self-test of split.py (run: python -I -m unittest discover -s tools/perception/realgap)."""

import json
import unittest

import split as s


class Split(unittest.TestCase):
    def test_sizes_disjoint_and_complete(self):
        sp = s.make_split()
        self.assertEqual((len(sp["dev"]), len(sp["test"])), (10, 20))
        self.assertFalse(set(sp["dev"]) & set(sp["test"]))
        self.assertEqual(sorted(sp["dev"] + sp["test"]), s.SEQUENCES)

    def test_the_rule_is_the_hash_rank(self):
        sp = s.make_split()
        worst_dev = max(s.rank_key(n) for n in sp["dev"])
        best_test = min(s.rank_key(n) for n in sp["test"])
        self.assertLess(worst_dev, best_test)
        # Independent of the input order.
        self.assertEqual(s.make_split(list(reversed(s.SEQUENCES))), sp)

    def test_bytes_are_stable(self):
        self.assertEqual(s.split_bytes(s.make_split()), s.split_bytes(s.make_split()))

    def test_bad_arguments(self):
        with self.assertRaises(ValueError):
            s.make_split(["a", "a", "b"], 1)
        with self.assertRaises(ValueError):
            s.make_split(["a", "b"], 2)

    def test_the_urfall_file_is_the_one_written_on_2026_11_28(self):
        import hashlib

        self.assertEqual(hashlib.sha256(s.split_bytes(s.make_split())).hexdigest(), "8f90780510f059b87043089068655708f5b9052f9f47699ad8ff3b521bf752e8")

    def test_the_caucafall_file_is_the_one_written_on_2026_11_28(self):
        import hashlib

        sp = s.make_caucafall_split()
        self.assertEqual(hashlib.sha256(s.split_bytes(sp)).hexdigest(), "73d4b58e0909c7c6ee072ab93f56e380e5eaee754850d1d1296d2deca6518d53")
        self.assertEqual((sp["dev"], sp["test"]), (["subject-02", "subject-05", "subject-07", "subject-08"], ["subject-01", "subject-03", "subject-04", "subject-06", "subject-09", "subject-10"]))

    def test_caucafall_split_is_by_subject(self):
        sp = s.make_caucafall_split()
        self.assertEqual((len(sp["dev"]), len(sp["test"]), sp["unit"]), (4, 6, "subject"))
        self.assertEqual(sorted(sp["dev"] + sp["test"]), s.CAUCA_SUBJECTS)
        self.assertLess(max(s.rank_key(n, s.CAUCA_SALT) for n in sp["dev"]), min(s.rank_key(n, s.CAUCA_SALT) for n in sp["test"]))
        lines = [json.dumps({"subject": q, "frame": 1}) + "\n" for q in s.CAUCA_SUBJECTS]
        self.assertEqual(len(list(s.filter_lines(lines, set(sp["test"]), s.key_of(sp)))), 6)

    def test_load_refuses_a_tampered_file(self):
        import os
        import tempfile
        from pathlib import Path

        work = os.environ.get("REALGAP_WORK")
        if not work:
            self.skipTest("REALGAP_WORK not set")
        with tempfile.TemporaryDirectory(dir=work) as d:
            p = Path(d) / "x.json"
            sp = s.make_caucafall_split()
            p.write_bytes(s.split_bytes(sp))
            self.assertEqual(s.load(p), sp)
            sp["dev"], sp["test"] = sp["dev"][1:], sp["test"] + sp["dev"][:1]
            p.write_bytes(s.split_bytes(sp))
            with self.assertRaises(SystemExit):
                s.load(p)

    def test_filter_keeps_one_side(self):
        lines = [json.dumps({"sequence": q, "frame": k}) + "\n" for q in ("fall-01", "fall-02", "fall-03") for k in range(3)]
        kept = list(s.filter_lines(lines + ["\n"], {"fall-02"}))
        self.assertEqual(len(kept), 3)
        self.assertTrue(all(json.loads(l)["sequence"] == "fall-02" for l in kept))


class Subset(unittest.TestCase):
    def test_frames_and_rows_of_one_side(self):
        import os
        import tempfile
        from pathlib import Path

        work = os.environ.get("REALGAP_WORK")
        if not work:
            self.skipTest("REALGAP_WORK (a scratch directory) not set")
        with tempfile.TemporaryDirectory(dir=work) as d:
            prep, out = Path(d) / "prep", Path(d) / "out"
            prep.mkdir()
            rows = [{"sequence": q, "frame": k, "label": -1} for q in ("fall-01", "fall-02") for k in range(1, 4)]
            (prep / "index.jsonl").write_text("".join(json.dumps(r) + "\n" for r in rows))
            (prep / "frames.u8").write_bytes(b"".join(bytes([i]) * s.FRAME_BYTES for i in range(len(rows))))
            self.assertEqual(s.subset(prep, out, {"fall-02"}), 3)
            got = (out / "frames.u8").read_bytes()
            self.assertEqual(got, b"".join(bytes([i]) * s.FRAME_BYTES for i in (3, 4, 5)))
            self.assertEqual([json.loads(l)["sequence"] for l in (out / "index.jsonl").read_text().splitlines()], ["fall-02"] * 3)
            with self.assertRaises(FileExistsError):
                s.subset(prep, out, {"fall-02"})
            (prep / "frames.u8").write_bytes(bytes(5))
            with self.assertRaises(SystemExit):
                s.subset(prep, Path(d) / "out2", {"fall-02"})


if __name__ == "__main__":
    unittest.main()
