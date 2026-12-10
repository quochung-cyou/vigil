"""Self-test of caucafall_files.py on folders built here (no data): the layout rule, the pin list and the frame sources."""

import contextlib
import hashlib
import io
import json
import os
import tempfile
import unittest
import zipfile
from pathlib import Path

import caucafall_files as cf
import split

ACTS = [f"Act {k}" for k in range(1, 11)]


def build(root: Path, names: list[str], activities: int = 10, readme: bool = True) -> None:
    for i, n in enumerate(names):
        for act in ACTS[:activities]:
            d = root / n / act
            d.mkdir(parents=True)
            (d / "frame0001.png").write_bytes(bytes([i]) * 10)
            (d / "frame0001.txt").write_text("1 0.5 0.5 0.2 0.4\n")
    root.mkdir(parents=True, exist_ok=True)
    if readme:
        (root / "README.txt").write_text("documentation\n")


def build_v4(given: Path, extra: dict[str, bytes] | None = None) -> Path:
    """CAUCAFall V4's shape (Amendment 2): the given folder holds one wrapper folder, which holds the folder of the
    ten subjects and, beside it, the documentation (8 figures and a sheet). Returns ROOT."""
    outer = given / "Dataset CAUCAFall"
    root = outer / "CAUCAFall"
    build(root, SUBJECTS, readme=False)
    for k in range(1, 9):
        (outer / f"Figure{k}.jpeg").write_bytes(bytes([k]) * 5)
    (outer / "Dataset description.xlsx").write_bytes(b"sheet")
    for name, data in (extra or {}).items():
        (outer / name).write_bytes(data)
    return root


SUBJECTS = [f"Subject.{i}" for i in range(1, 11)]


class Base(unittest.TestCase):
    def setUp(self):
        work = os.environ.get("REALGAP_WORK")
        if not work:
            self.skipTest("REALGAP_WORK not set")
        self.tmp = tempfile.TemporaryDirectory(dir=work)
        self.d = Path(self.tmp.name)
        self.split = self.d / "split.json"
        self.split.write_bytes(split.split_bytes(split.make_caucafall_split()))

    def tearDown(self):
        self.tmp.cleanup()

    def run_main(self, argv) -> tuple[int, str]:
        out = io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(io.StringIO()):
            code = cf.main(argv)
        return code, out.getvalue()

    def pin(self, root: Path, tag: str = "") -> tuple[int, str, Path, Path]:
        pins, rows = self.d / f"pins{tag}.json", self.d / f"rows{tag}.json"
        code, out = self.run_main(["pin", str(root), "--split", str(self.split), "--out", str(pins), "--test-rows", str(rows)])
        return code, out, pins, rows


class Pins(Base):
    def test_the_committed_list_holds_no_test_name_size_or_count_per_file(self):
        r = self.d / "dl"
        build(r, SUBJECTS)
        code, out, pins, rows = self.pin(r)
        self.assertEqual(code, 0)
        p = json.loads(pins.read_text())
        self.assertEqual(set(p), {"schema", "split_sha256", "wrapper", "doc", "dev", "test"})  # no absolute root
        self.assertEqual(set(p["test"]), {"files", "bytes", "sha256"})
        self.assertEqual([x["path"] for x in p["doc"]], ["README.txt"])
        self.assertEqual({x["subject"] for x in p["dev"]}, {"subject-02", "subject-05", "subject-07", "subject-08"})
        self.assertEqual(len(p["dev"]), 4 * 10 * 2)
        text = pins.read_text() + out
        for n in (1, 3, 4, 6, 9, 10):  # no test subject's folder is named, in the file or on the screen
            self.assertNotIn(f"Subject.{n}/", text)
        t = json.loads(rows.read_text())["test"]
        self.assertEqual((p["test"]["files"], p["test"]["bytes"]), (len(t), sum(x["bytes"] for x in t)))
        lines = "".join(f"{x['path']}\t{x['bytes']}\t{x['sha256']}\n" for x in sorted(t, key=lambda x: x["path"]))
        self.assertEqual(p["test"]["sha256"], hashlib.sha256(lines.encode()).hexdigest())
        self.assertEqual(p["split_sha256"], hashlib.sha256(self.split.read_bytes()).hexdigest())
        # Written once.
        with self.assertRaises(SystemExit):
            self.pin(r)

    def test_verify_checks_the_rows_and_the_files(self):
        r = self.d / "dl"
        build(r, SUBJECTS)
        _, _, pins, rows = self.pin(r)
        args = ["verify", str(r), "--split", str(self.split), "--pins", str(pins), "--test-rows", str(rows)]
        code, out = self.run_main(args)
        self.assertEqual(code, 0)
        self.assertNotIn("Subject.", out)
        (r / "Subject.3" / "Act 2" / "frame0001.png").write_bytes(b"changed!!!")  # same size, other bytes
        self.assertEqual(self.run_main(args)[0], 1)
        (r / "Subject.3" / "Act 2" / "frame0001.png").write_bytes(bytes([2]) * 10)
        self.assertEqual(self.run_main(args)[0], 0)
        # A file added after pinning, on either side, shows.
        added = r / "Subject.3" / "Act 2" / "frame0002.png"
        added.write_bytes(b"new")
        self.assertEqual(self.run_main(args)[0], 1)
        added.rename(self.d / "moved-out.png")
        (r / "Subject.2" / "Act 1" / "extra.txt").write_text("x")
        self.assertEqual(self.run_main(args)[0], 1)
        (r / "Subject.2" / "Act 1" / "extra.txt").rename(self.d / "moved-out.txt")
        self.assertEqual(self.run_main(args)[0], 0)
        t = json.loads(rows.read_text())
        t["test"] = t["test"][1:]
        rows.write_text(json.dumps(t))
        self.assertEqual(self.run_main(args)[0], 1)

    def test_a_wrapper_folder_and_macosx_are_looked_through(self):
        r = self.d / "dl"
        build(r / "CAUCAFall_v4", SUBJECTS)
        (r / "__MACOSX" / "CAUCAFall_v4").mkdir(parents=True)
        (r / "__MACOSX" / "CAUCAFall_v4" / "._README.txt").write_bytes(b"x")
        (r / "CAUCAFall_v4" / "Subject.2" / "__MACOSX").mkdir()
        (r / "CAUCAFall_v4" / "Subject.2" / "__MACOSX" / "._x").write_bytes(b"x")
        code, _, pins, _ = self.pin(r)
        self.assertEqual(code, 0)
        p = json.loads(pins.read_text())
        self.assertEqual(p["wrapper"], "CAUCAFall_v4")
        self.assertFalse(any("__MACOSX" in x["path"] for x in p["dev"] + p["doc"]))

    def test_per_subject_archives_are_unpacked_in_place(self):
        src = self.d / "src"
        build(src, SUBJECTS)
        r = self.d / "dl"
        r.mkdir()
        (r / "README.txt").write_text("documentation\n")
        for n in SUBJECTS:
            with zipfile.ZipFile(r / f"{n}.zip", "w") as z:
                for f in sorted((src / n).rglob("*")):
                    if f.is_file():
                        z.write(f, f.relative_to(src / n).as_posix())
                z.writestr("__MACOSX/._junk", b"x")
        self.assertEqual(self.run_main(["unpack", str(r)])[0], 0)
        self.assertTrue((r / "Subject.4" / "Act 10" / "frame0001.png").is_file())
        self.assertFalse((r / "Subject.4" / "__MACOSX").exists())
        code, _, pins, _ = self.pin(r)
        self.assertEqual(code, 0)
        p = json.loads(pins.read_text())
        self.assertIn("Subject.2.zip", [x["path"] for x in p["dev"]])  # a dev subject's archive is the dev side's
        self.assertNotIn("Subject.3.zip", pins.read_text())  # a test subject's is in the digest only
        self.assertEqual(self.run_main(["unpack", str(r)])[1].strip(), "unpacked 0 per-subject archives")

    def test_a_wrapper_folder_inside_a_subjects_archive_is_stripped(self):
        src = self.d / "src"
        build(src, SUBJECTS)
        r = self.d / "dl"
        r.mkdir()
        for n in SUBJECTS:
            with zipfile.ZipFile(r / f"{n}.zip", "w") as z:
                z.writestr(f"{n}/", b"")  # the wrapper's own entry
                for f in sorted((src / n).rglob("*")):
                    if f.is_file():
                        z.write(f, f"{n}/" + f.relative_to(src / n).as_posix())
        self.assertEqual(self.run_main(["unpack", str(r)])[0], 0)
        self.assertTrue((r / "Subject.7" / "Act 3" / "frame0001.png").is_file())
        self.assertFalse((r / "Subject.7" / "Subject.7").exists())
        self.assertEqual(cf.layout(r)[1], "")
        self.assertEqual(len(cf.layout(r)[2]), 10)

    def test_an_unsafe_archive_member_stops(self):
        r = self.d / "dl"
        r.mkdir()
        with zipfile.ZipFile(r / "Subject.1.zip", "w") as z:
            z.writestr("../escape.txt", b"x")
        self.assertEqual(self.run_main(["unpack", str(r)])[0], 2)
        self.assertFalse((self.d / "escape.txt").exists())
        self.assertFalse((r / "Subject.1").exists())


class Layout(Base):
    def test_documentation_beside_the_wrappers_one_folder_is_passed_and_pinned(self):
        """Amendment 2: ROOT is the folder of the ten subjects below a wrapper that holds it beside the
        documentation; the documentation is pinned by its path below the given folder, and verify checks it."""
        given = self.d / "unpacked"
        root = build_v4(given)
        r, wrapper, dirs, passed = cf.layout(given)
        self.assertEqual((r, wrapper, len(dirs)), (root, "Dataset CAUCAFall/CAUCAFall", 10))
        self.assertEqual(sorted(p.name for p in passed), ["Dataset description.xlsx"] + [f"Figure{k}.jpeg" for k in range(1, 9)])
        code, out, pins, rows = self.pin(given)
        self.assertEqual(code, 0, out)
        p = json.loads(pins.read_text())
        self.assertEqual(p["wrapper"], "Dataset CAUCAFall/CAUCAFall")
        self.assertEqual([x["path"] for x in p["doc"]], ["Dataset CAUCAFall/Dataset description.xlsx"] + [f"Dataset CAUCAFall/Figure{k}.jpeg" for k in range(1, 9)])
        self.assertTrue(all(x["path"].startswith("Subject.") for x in p["dev"]), "the subjects' paths stay below ROOT")
        self.assertIn("doc: 9 files", out)
        args = ["verify", str(given), "--split", str(self.split), "--pins", str(pins), "--test-rows", str(rows)]
        self.assertEqual(self.run_main(args)[0], 0)
        (given / "Dataset CAUCAFall" / "Figure3.jpeg").write_bytes(b"changed")
        self.assertEqual(self.run_main(args)[0], 1, "a changed file above ROOT shows")

    def test_what_the_wrapper_rule_still_stops_or_keeps(self):
        # Two folders beside the documentation: no single folder to pass, and neither holds a number.
        two = self.d / "two"
        build_v4(two)
        (two / "Dataset CAUCAFall" / "Extras").mkdir()
        with self.assertRaises(cf.Refused):
            cf.layout(two)
        # An archive beside the one folder: the folder is not passed, so the subjects' folder is not ROOT.
        arch = self.d / "arch"
        build_v4(arch, {"more.zip": b"PK"})
        with self.assertRaises(cf.Refused):
            cf.layout(arch)
        self.assertEqual(cf.resolve_root(arch)[1], "Dataset CAUCAFall")
        # One subject unpacked beside the other nine's archives stays ROOT, and is unpacked there as before.
        src = self.d / "src"
        build(src, SUBJECTS)
        part = self.d / "part"
        build(part, SUBJECTS[:1])
        for n in SUBJECTS[1:]:
            with zipfile.ZipFile(part / f"{n}.zip", "w") as z:
                for f in sorted((src / n).rglob("*")):
                    if f.is_file():
                        z.write(f, f.relative_to(src / n).as_posix())
        self.assertEqual(cf.resolve_root(part)[:2], (part, ""))
        self.assertEqual(self.run_main(["unpack", str(part)])[0], 0)
        self.assertEqual(len(cf.layout(part)[2]), 10)

    def test_anything_but_ten_subjects_with_ten_activities_stops(self):
        bad = [
            (SUBJECTS[:9], 10),  # nine
            (SUBJECTS + ["Subject.11"], 10),  # eleven
            ([f"Subject.{i}" for i in range(2, 12)], 10),  # 2-11
            (SUBJECTS + ["Subject.1 copy"], 10),  # a number twice
            (SUBJECTS[:9] + ["S10 take 2"], 10),  # two numbers in a name
            (SUBJECTS + ["extras"], 10),  # a folder with no number
            (SUBJECTS, 9),  # nine activities each
        ]
        for k, (names, acts) in enumerate(bad):
            r = self.d / f"bad{k}"
            build(r, names, acts)
            with self.assertRaises(cf.Refused, msg=str(names)):
                cf.layout(r)

    def test_a_symlink_stops_and_a_stop_writes_nothing(self):
        r = self.d / "dl"
        build(r, SUBJECTS)
        (r / "Subject.3" / "Act 1" / "link").symlink_to(r / "README.txt")
        code, _, pins, rows = self.pin(r)
        self.assertEqual(code, 2)
        self.assertFalse(pins.exists() or rows.exists())


NAMED = ["Fall back", "Fall forward", "Fall left", "Fall right", "Fall sitting", "Walk", "Hop", "Pick up", "Sit", "Kneel"]


class Kinds(Base):
    """The kinds by C1's patterns, from folder names only (New 2, and the early count at RV.6 step 5)."""

    def setUp(self):
        super().setUp()
        import c1

        ex = json.loads((Path(c1.__file__).parent / "c1_examples.json").read_text())
        self.c1 = self.d / "c1.json"
        self.c1.write_text(json.dumps(c1.expand(ex["base"], {"set": {"/outcomes": None}})))  # C1's items, as at step 5
        self.r = self.d / "dl"
        for i, n in enumerate(SUBJECTS):
            for act in NAMED:
                (self.r / n / act).mkdir(parents=True)
        (self.r / "README.txt").write_text("documentation\n")

    def kinds(self) -> tuple[int, str]:
        return self.run_main(["kinds", str(self.r), "--split", str(self.split), "--c1", str(self.c1)])

    def test_the_matches_are_c1s_lists_and_the_test_side_counts(self):
        code, out = self.kinds()
        self.assertEqual(code, 0, out)
        self.assertIn("subject-03: 5 fall, 1 kneeling, 4 activity, 0 both", out)
        for name in NAMED:  # no test subject's folder is named
            self.assertNotIn(name, out)
        found = cf.kinds(self.r, json.loads(self.c1.read_text())["items"])
        self.assertEqual(sorted(found["subject-02"]["activity"]), sorted(["Walk", "Hop", "Pick up", "Sit"]))

    def test_a_development_folder_the_lists_do_not_match_fails(self):
        (self.r / "Subject.5" / "Fall left").rename(self.r / "Subject.5" / "Fell left")
        code, out = self.kinds()
        self.assertEqual(code, 1)
        self.assertIn("subject-05: the falls pattern matches", out)

    def test_a_development_mismatch_says_nothing_of_the_test_side(self):
        (self.r / "Subject.5" / "Fall left").rename(self.r / "Subject.5" / "Fell left")
        (self.r / "Subject.3" / "Fall sitting").rename(self.r / "Subject.3" / "Sitting fall")
        code, out = self.kinds()
        self.assertEqual(code, 1)
        for s in ("subject-01", "subject-03", "subject-04", "subject-06", "subject-09", "subject-10"):
            self.assertNotIn(s, out)
        self.assertIn("subject-05", out)

    def test_a_test_subject_with_other_kinds_stops(self):
        (self.r / "Subject.3" / "Fall sitting").rename(self.r / "Subject.3" / "Sitting fall")
        code, out = self.kinds()
        self.assertEqual(code, 2)
        self.assertIn("subject-03: 4 fall, 1 kneeling, 5 activity, 0 both", out)
        self.assertNotIn("Sitting fall", out)

    def test_a_folder_matching_both_patterns_stops(self):
        (self.r / "Subject.9" / "Kneel").rename(self.r / "Subject.9" / "Fall to kneel")
        self.assertEqual(self.kinds()[0], 2)
        self.assertEqual(cf.kind_of("FALL to KNEEL", "fall*", "*kneel*"), "both")
        self.assertEqual(cf.kind_of("Kneeling", "fall*", "*kneel*"), "kneeling")


class Sources(Base):
    def test_only_labelled_png_frames_and_the_avi_is_never_opened(self):
        a = self.d / "Act 1"
        a.mkdir()
        for name in ("frame0002.png", "frame0001.png", "frame0001.txt", "frame0002.txt", "frame0003.png", "frame0009.txt"):
            (a / name).write_bytes(b"x")
        avi = a / "Fall forward.avi"
        avi.write_bytes(b"RIFF....AVI ")
        avi.chmod(0)  # any attempt to open it would fail
        try:
            pairs, other = cf.sources(a)
        finally:
            avi.chmod(0o600)
        self.assertEqual([(p.name, t.name) for p, t in pairs], [("frame0001.png", "frame0001.txt"), ("frame0002.png", "frame0002.txt")])
        self.assertEqual((other[".avi"], other["unlabelled .png"], other["label without frame"]), (1, 1, 1))
        self.assertNotIn(".avi", " ".join(p.name for pair in pairs for p in pair))


if __name__ == "__main__":
    unittest.main()
