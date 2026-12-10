"""Tests of perception/real_caucafall.py (RV.2.1, row R2).

- The check, on synthetic prepared sides: zero frames, made-up rows in RV.2.1's fields, and c1_examples.json's C1.
- The preparation, end to end on a download built here (ten subjects, the C1 example's folder names, small 3:2 frames
  in grey and colour, YOLO label files), under c1_examples.json's documents.
- The parsing, on CAUCAFall's development subjects themselves, only when CAUCAFALL_ROOT names the download's given
  folder (RV.6 step 4: after PINS, the development folders and the documentation only). It reads nothing of a test
  subject. Without CAUCAFALL_ROOT it is skipped.

    REALGAP_WORK=<scratch dir below code/target-*/> [CAUCAFALL_ROOT=<the download>] python -I -B -m unittest discover -s tools/perception -p test_real_caucafall.py

Scratch goes to a temporary folder under REALGAP_WORK, else under the system's temporary folder (TMPDIR); the tests
that write a side (`prepare`, `--out-json`) need REALGAP_WORK, as these write only below code/target-*/
(safe_out.py).
"""

import contextlib
import hashlib
import io
import json
import os
import re
import sys
import tempfile
import unittest
from collections import Counter
from pathlib import Path

import numpy as np

REPO = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(REPO / "perception"))

import real_caucafall as rc  # noqa: E402

c1 = rc.c1mod
EXAMPLES = json.loads((rc.REALGAP / "c1_examples.json").read_text())
PX = rc.W * rc.H


def sha(b: bytes) -> str:
    return hashlib.sha256(b).hexdigest()


def video(subject: str, activity: str, kind: str, n: int = 2, *, scored: bool = True, first_floor: bool = True, boxes=None) -> list[dict]:
    """One video's rows: n frames at 23 fps, on the floor from the second frame if a fall (its first on-the-floor
    time with `first_floor`), every frame not scored without `scored`."""
    rows = []
    for k in range(n):
        label = 0 if not scored else (1 if kind == "fall" and k >= 1 else -1)
        rows.append({
            "subject": subject, "sequence": f"{subject}/{activity}", "activity": activity, "kind": kind, "frame": k, "t": k / 23,
            "label": label, "scored": label != 0, "first_floor_t": (1 / 23 if kind == "fall" and first_floor and scored else None),
            "boxes": boxes if boxes is not None else [[100, 40, 140, 160]], "lighting": "ir", "raw_label": "made up",
        })
    return rows


def subject_videos(subject: str, falls: int = 5, kneeling: int = 1, activities: int = 4, unscored: int = 0) -> list[dict]:
    """A subject's videos: falls, kneeling and other activities; the first `unscored` not-kneeling videos keep no
    scored frame (falls first, then activities)."""
    specs = [("fall", f"Fall {i + 1}") for i in range(falls)] + [("activity", f"Walk {i + 1}") for i in range(activities)]
    rows = []
    for j, (kind, name) in enumerate(specs):
        rows += video(subject, name, kind, scored=j >= unscored)
    for i in range(kneeling):
        rows += video(subject, f"Kneel {i + 1}", "kneeling")
    return rows


def write_side(d: Path, rows: list[dict], *, subjects=None, fit="pillarbox", name="side") -> Path:
    """A prepared side: index.jsonl, zero frames of the right length, and prepared.json naming them."""
    side = d / name
    side.mkdir()
    index = "".join(json.dumps(r) + "\n" for r in rows).encode()
    frames = bytes(len(rows) * PX)
    (side / "index.jsonl").write_bytes(index)
    (side / "frames.u8").write_bytes(frames)
    subj = sorted({r["subject"] for r in rows}) if subjects is None else subjects
    prepared = {"dataset": "CAUCAFall", "c1_items_sha256": EXAMPLES["base"]["items_sha256"], "fit": fit, "subjects": subj, "frames_sha256": sha(frames), "index_sha256": sha(index)}
    (side / "prepared.json").write_text(json.dumps(prepared))
    return side


class Check(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory(dir=os.environ.get("REALGAP_WORK"))
        self.d = Path(self.tmp.name)
        self.c1 = self.d / "c1.json"
        self.c1.write_text(json.dumps(EXAMPLES["base"]))
        self.items = self.d / "c1-items.json"
        self.items.write_text(json.dumps(EXAMPLES["base"] | {"outcomes": None}))

    def tearDown(self):
        self.tmp.cleanup()

    def run_check(self, side: Path, *extra: str, c1_path: Path | None = None) -> tuple[int, str]:
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            code = rc.main(["--check", str(side), "--c1", str(c1_path or self.c1), *extra])
        return code, out.getvalue()

    def refused(self, side: Path, *extra: str, c1_path: Path | None = None) -> str:
        with self.assertRaises(SystemExit) as e:
            self.run_check(side, *extra, c1_path=c1_path)
        self.assertTrue(str(e.exception).startswith("refused:"), str(e.exception))
        return str(e.exception)

    def make_test_side(self, name: str = "side", **per_subject) -> Path:
        rows = []
        for s in rc.test_subjects():
            rows += subject_videos(s, **per_subject.get(s, {}))
        return write_side(self.d, rows, name=name)

    def test_enough_test_videos_pass_and_print_per_subject_numbers_only(self):
        side = self.make_test_side(**{"subject-01": {"unscored": 2}})
        code, out = self.run_check(side)
        self.assertEqual(code, 0, out)
        self.assertIn("subject-01: 10 videos, 5 fall, 1 kneeling, 4 activity; 7 of the 9 not kneeling scored", out)
        self.assertIn("subject-10: 10 videos, 5 fall, 1 kneeling, 4 activity; 9 of the 9 not kneeling scored", out)
        self.assertIn("RV.2.1's counts pass", out)
        self.assertEqual(rc.test_subjects(), ["subject-01", "subject-03", "subject-04", "subject-06", "subject-09", "subject-10"])
        for name in ("Fall 1", "Walk 1", "Kneel 1"):
            self.assertNotIn(name, out, "nothing per video")

    def test_a_test_subject_with_other_kinds_stops_the_plan(self):
        side = self.make_test_side(**{"subject-03": {"falls": 4, "activities": 5}})
        code, out = self.run_check(side)
        self.assertEqual(code, 2, out)
        self.assertIn("stop: the kinds: subject-03: 4 fall, 1 kneeling, 0 both, not 5, 1 and 0", out)
        self.assertIn("the test is not spent, the test subjects stay sealed, and the engineering review decides", out)

    def test_too_few_subjects_keeping_seven_scored_videos_stops_the_plan(self):
        # One subject below 7 stays in: 5 of the 6 keep 7 or more.
        code, out = self.run_check(self.make_test_side(**{"subject-04": {"unscored": 3}}))
        self.assertEqual(code, 0, out)
        self.assertIn("subject-04: 10 videos, 5 fall, 1 kneeling, 4 activity; 6 of the 9 not kneeling scored", out)
        # Two below 7: 4 of the 6, a stop.
        side = self.make_test_side("two-short", **{"subject-04": {"unscored": 3}, "subject-09": {"unscored": 5}})
        code, out = self.run_check(side)
        self.assertEqual(code, 2, out)
        self.assertIn("stop: the scored videos: 4 of the 6 test subjects keep at least 7 scored videos of the 9 not kneeling, fewer than 5", out)
        self.assertNotIn("stop: the kinds", out)

    def test_a_fall_without_its_first_on_the_floor_frame_is_not_scored(self):
        rows = [r for r in subject_videos("subject-06") if not r["activity"].startswith("Fall")]
        for i in range(5):
            rows += video("subject-06", f"Fall {i + 1}", "fall", first_floor=i >= 3)
        vids = rc.videos(rows)
        self.assertEqual([rc.not_scored(vids[f"subject-06/Fall {i + 1}"]) for i in range(5)], [rc.NO_FIRST_FLOOR] * 3 + [None] * 2)
        self.assertEqual(rc.not_scored(vids["subject-06/Kneel 1"]), None)
        self.assertEqual(rc.per_subject(vids, ["subject-06"])["subject-06"]["scored"], 6)
        no_frame = rc.videos(video("subject-06", "Walk", "activity", scored=False))
        self.assertEqual(rc.not_scored(no_frame["subject-06/Walk"]), rc.NO_SCORED_FRAME)

    def test_the_rules_names_are_vigil_realdatas(self):
        rs = (REPO / "code" / "crates" / "vigil-perception-lab" / "src" / "realdata.rs").read_text()
        for const, words in (("NO_SCORED_FRAME", rc.NO_SCORED_FRAME), ("NO_FIRST_FLOOR", rc.NO_FIRST_FLOOR)):
            self.assertIn(f'pub const {const}: &str = "{words}";', rs)
        self.assertEqual((rc.VIDEOS_PER_SUBJECT, rc.SCORED_MIN, rc.SUBJECTS_MIN), (10, 7, 5))

    def test_a_test_side_whose_files_are_not_the_ones_prepared_is_refused_before_a_row_is_read(self):
        side = self.make_test_side()
        index = (side / "index.jsonl").read_bytes()
        (side / "index.jsonl").write_bytes(index.replace(b'"label": -1', b'"label": 1', 1))
        self.assertIn("is a test-side set, and these are not the files its prepared.json names: index.jsonl (sha256 ", self.refused(side))
        (side / "index.jsonl").write_bytes(index)
        frames = bytearray((side / "frames.u8").read_bytes())
        frames[-1] = 1
        (side / "frames.u8").write_bytes(frames)
        self.assertIn("frames.u8 (sha256 ", self.refused(side))
        (side / "frames.u8").write_bytes(bytes(len(frames)))
        self.assertIn("items only", self.refused(side, c1_path=self.items), "the test side needs the complete C1")
        self.assertEqual(self.run_check(side)[0], 0)

    def test_the_test_sides_refusals(self):
        all_six = self.make_test_side()
        self.assertIn("writes the preparation check of the four development subjects", self.refused(all_six, "--out-json", str(self.d / "o.json")))
        five = write_side(self.d, [r for r in subject_videos("subject-01") + subject_videos("subject-03")], name="two")
        self.assertIn("the six test subjects", self.refused(five))
        rows = []
        for s in rc.test_subjects():
            rows += subject_videos(s, activities=3 if s == "subject-09" else 4)
        self.assertIn("subject-09: not 10 videos in the index", self.refused(write_side(self.d, rows, name="nine")))
        both = write_side(self.d, subject_videos("subject-01") + subject_videos("subject-02"), name="both")
        self.assertIn("both sides", self.refused(both))
        named = write_side(self.d, subject_videos("subject-01"), subjects=["subject-01", "subject-03"], name="named")
        self.assertIn("are not prepared.json's", self.refused(named))

    def test_rows_are_refused_as_vigil_realdata_refuses_them(self):
        good = subject_videos("subject-02", falls=1, kneeling=0, activities=1)
        cases = [
            ("label", 2, "label 2 with scored"),
            ("label", 1.0, "label 1.0 with scored"),
            ("scored", False, "with scored False"),
            ("boxes", [[1, 2, 3]], "boxes are not a list"),
            ("lighting", "dusk", "lighting 'dusk'"),
            ("sequence", "subject-02-Fall 1", "is not subject/activity"),
        ]
        for key, value, words in cases:
            rows = json.loads(json.dumps(good))
            rows[1][key] = value
            with self.assertRaises(SystemExit) as e:
                rc.videos(rows)
            self.assertIn(words, str(e.exception), key)
        rows = json.loads(json.dumps(good))
        del rows[0]["raw_label"]
        with self.assertRaises(SystemExit) as e:
            rc.videos(rows)
        self.assertIn("no raw_label", str(e.exception))
        rows = json.loads(json.dumps(good))
        rows[2]["first_floor_t"] = 0.5
        rows[3]["first_floor_t"] = 0.5
        with self.assertRaises(SystemExit) as e:
            rc.videos(rows)
        self.assertIn("only a fall video has one", str(e.exception))
        rows = json.loads(json.dumps(good))
        rows[1]["t"] = rows[0]["t"]
        with self.assertRaises(SystemExit) as e:
            rc.videos(rows)
        self.assertIn("times do not rise", str(e.exception))
        rows = json.loads(json.dumps(good))
        rows[1]["kind"] = "activity"
        with self.assertRaises(SystemExit) as e:
            rc.videos(rows)
        self.assertIn("rows differ in subject, activity, kind or first_floor_t", str(e.exception))

    def test_the_development_side_reports_the_preparation_check(self):
        # Per subject: 1 box cut by the frame's edge of 4, each 40 x 120 px inside (or 20 x 120 when cut).
        rows = []
        for s in c1.DEV:
            rows += video(s, "Fall 1", "fall", n=2, boxes=[[100, 40, 140, 160], [300, 40, 340, 160]])
            rows += video(s, "Walk 1", "activity", n=2, boxes=[[10, 10, 50, 130]])
        side = write_side(self.d, rows)
        pc = rc.prep_check(rows)
        self.assertEqual(pc, {"boxes": 24, "whole": 16 / 24, "median_area": 40 * 120 / (rc.W * rc.H)})
        code, out = self.run_check(side, c1_path=self.items)
        self.assertEqual(code, 0, out)
        self.assertIn("CAUCAFall, development side: 4 subjects, 8 videos, 16 frames", out)
        self.assertIn("the preparation check (pillarbox): 24 boxes, 0.6667 wholly inside (needs 0.99), median area 0.0833 of the frame (needs 0.01)", out)
        # A development difference from prepared.json is recorded, not refused (a probe's frames).
        (side / "frames.u8").write_bytes(b"\x01" + bytes(16 * rc.W * rc.H - 1))
        code, out = self.run_check(side, c1_path=self.items)
        self.assertEqual(code, 0, out)
        self.assertRegex(out, re.compile(r"frames\.u8 sha256 ([0-9a-f]{64}), prepared\.json names (?!\1)[0-9a-f]{64}"))
        self.assertEqual(rc.prep_check([{"boxes": [[-10, 0, 10, 20]]}]), {"boxes": 1, "whole": 0.0, "median_area": 10 * 20 / (rc.W * rc.H)})

    def test_the_development_sides_out_json_is_c1s_prep_check_source(self):
        if not os.environ.get("REALGAP_WORK"):
            self.skipTest("REALGAP_WORK not set: --out-json writes only below code/target-*/")
        rows = []
        for s in c1.DEV:
            rows += video(s, "Walk 1", "activity")
        side = write_side(self.d, rows, fit="centre-crop")
        out = self.d / "prep-check.json"
        code, text = self.run_check(side, "--out-json", str(out), c1_path=self.items)
        self.assertEqual(code, 0, text)
        src = json.loads(out.read_text())
        fmt = c1.SOURCE_FORMATS["prep_check"]
        self.assertEqual(sorted(src), sorted(fmt["keys"]))
        self.assertEqual((src["schema"], src["c1_items_sha256"], src["fit"], src["subjects"]), (fmt["schema"], EXAMPLES["base"]["items_sha256"], "centre-crop", list(c1.DEV)))
        self.assertEqual(src["prep_check"], rc.prep_check(rows))
        self.assertIn(f"sha256 {c1.file_sha256(out)}", text)
        before = out.read_bytes()
        self.assertIn("exists", self.refused(side, "--out-json", str(out), c1_path=self.items))
        self.assertEqual(out.read_bytes(), before)
        one = write_side(self.d, video("subject-02", "Walk 1", "activity"), name="one")
        self.assertIn("four development subjects", self.refused(one, "--out-json", str(self.d / "p2.json"), c1_path=self.items))


# The C1 example's folder names: its patterns ("fall*", "*kneel*") and dev_videos name these.
ACTIVITIES = ["Fall back", "Fall forward", "Fall left", "Fall right", "Fall sitting", "Kneel", "Walk", "Hop", "Pick up object", "Sit down"]
FALL_FRAMES, OTHER_FRAMES, FLOOR_FROM = 40, 10, 20
SIZE = (30, 20)  # 3:2, as CAUCAFall's 720 x 480


def frame_png(path: Path, *, grey: bool, size=SIZE, rgba_alpha: int | None = None) -> None:
    from PIL import Image

    a = np.full((size[1], size[0], 3), 100, np.uint8)
    if not grey:
        a[..., 0] = 140
    img = Image.fromarray(a)  # (h, w, 3) uint8: RGB
    if rgba_alpha is not None:
        img = img.convert("RGBA")
        img.putalpha(rgba_alpha)
    img.save(path)


def build_download(given: Path, unlabelled: set = frozenset()) -> Path:
    """Ten subjects of ten activity folders: each frame k (from 1) a .png, grey on odd k and colour on even k, with
    a YOLO label "1" (the C1 example maps it to not_floor), a fall's from frame FLOOR_FROM + 1 on "0" (floor); a
    classes.txt and an .avi beside them. subject-05/Walk, and each (subject number, folder) in `unlabelled`, has no
    label file (C1's example excludes subject-05/Walk). Subject-08's first video's frames are RGBA, alpha 255."""
    root = given / "Dataset X" / "CAUCAFall"
    for n in range(1, 11):
        for j, act in enumerate(ACTIVITIES):
            a = root / f"Subject.{n}" / act
            a.mkdir(parents=True)
            fall = act.startswith("Fall")
            for i in range(FALL_FRAMES if fall else OTHER_FRAMES):
                stem = f"c{j}s{n}{i + 1:05d}"  # digits: j, n, then the frame number
                frame_png(a / f"{stem}.png", grey=i % 2 == 0, rgba_alpha=255 if (n, j) == (8, 0) else None)
                if (n, act) == (5, "Walk") or (n, act) in unlabelled:
                    continue
                cls = "0" if fall and i >= FLOOR_FROM else "1"
                (a / f"{stem}.txt").write_text(f"{cls} 0.5 0.5 0.25 0.5\n")
            (a / "classes.txt").write_text("nofall\r\nfall\r\n")
            (a / f"{act}.avi").write_bytes(b"not a video")
    (given / "Dataset X" / "Dataset details.xlsx").write_bytes(b"documentation")
    return root


@unittest.skipUnless(os.environ.get("REALGAP_WORK"), "REALGAP_WORK not set: a side is written only below code/target-*/")
class Prepare(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory(dir=os.environ["REALGAP_WORK"])
        self.d = Path(self.tmp.name)
        self.given = self.d / "download"
        self.root = build_download(self.given)
        self.split = self.d / "split.json"
        self.split.write_bytes(rc.splitmod.split_bytes(rc.splitmod.make_caucafall_split()))
        self.c1 = self.d / "c1.json"
        self.c1.write_text(json.dumps(EXAMPLES["base"]))
        self.items = self.d / "c1-items.json"
        self.items.write_text(json.dumps(EXAMPLES["base"] | {"outcomes": None}))
        self.dev, self.test = sorted(c1.DEV), rc.test_subjects()

    def tearDown(self):
        self.tmp.cleanup()

    def prep(self, subjects, out="side", c1_path=None, fit="pillarbox") -> Path:
        o = self.d / out
        rc.prepare(c1_path or self.items, self.given, self.split, subjects, fit, o)
        return o

    def refused(self, subjects, out="bad", c1_path=None, fit="pillarbox") -> str:
        with self.assertRaises(SystemExit) as e:
            self.prep(subjects, out, c1_path, fit)
        self.assertTrue(str(e.exception).startswith("refused:"), str(e.exception))
        self.assertFalse((self.d / out).exists(), "a refusal writes nothing")
        return str(e.exception)

    def rows(self, side: Path) -> list[dict]:
        return [json.loads(x) for x in (side / "index.jsonl").read_text().splitlines()]

    def test_the_development_side_is_prepared_by_c1s_items(self):
        side = self.prep(self.dev)
        rows = self.rows(side)
        self.assertEqual(len(rows), 4 * (5 * FALL_FRAMES + 5 * OTHER_FRAMES) - OTHER_FRAMES, "subject-05/Walk, excluded, has no label file")
        self.assertFalse(any(r["sequence"] == "subject-05/Walk" for r in rows))
        frames = (side / "frames.u8").read_bytes()
        self.assertEqual(len(frames), len(rows) * PX)
        prepared = json.loads((side / "prepared.json").read_text())
        self.assertEqual(prepared, {"dataset": "CAUCAFall", "c1_items_sha256": EXAMPLES["base"]["items_sha256"], "fit": "pillarbox", "subjects": self.dev, "frames_sha256": sha(frames), "index_sha256": sha((side / "index.jsonl").read_bytes())})
        fall = [r for r in rows if r["sequence"] == "subject-02/Fall back"]
        self.assertEqual([r["t"] for r in fall], [i / 23 for i in range(FALL_FRAMES)], "t = (k - k0) / f, k0 the first")
        # Floor from frame 20 (t 20/23); the onset window, 0.5 s each side, is not scored: frames 9 to 31.
        self.assertEqual([r["label"] for r in fall], [-1] * 9 + [0] * 23 + [1] * 8)
        self.assertEqual({r["first_floor_t"] for r in fall}, {20 / 23})
        self.assertEqual([r["scored"] for r in fall], [r["label"] != 0 for r in fall])
        self.assertEqual({(r["raw_label"], r["kind"]) for r in fall}, {("1", "fall"), ("0", "fall")})
        walk, kneel = ([r for r in rows if r["sequence"] == f"subject-02/{a}"] for a in ("Walk", "Kneel"))
        self.assertEqual({(r["kind"], r["label"], r["first_floor_t"]) for r in walk}, {("activity", -1, None)})
        self.assertEqual({(r["kind"], r["first_floor_t"]) for r in kneel}, {("kneeling", None)})
        # The box (0.5, 0.5, 0.25, 0.5) of a 3:2 frame, pillarboxed into 270 x 180 at x 25.
        self.assertEqual({json.dumps(r["boxes"]) for r in rows}, {json.dumps([[126.25, 45.0, 193.75, 135.0]])})
        self.assertEqual([r["lighting"] for r in fall[:4]], ["ir", "colour", "ir", "colour"])
        img = np.frombuffer(frames[:PX], np.uint8).reshape(rc.H, rc.W)
        self.assertEqual((img[90, 0], img[90, 319], img[90, 160]), (0, 0, 100), "black bars, the grey frame inside")
        # The side passes its own check, and every box lies inside the frame.
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            self.assertEqual(rc.main(["--check", str(side), "--c1", str(self.items)]), 0)
        self.assertIn(f"{len(rows)} boxes, 1.0000 wholly inside", out.getvalue())

    def variant(self, name: str, **items) -> Path:
        """C1's example with these items changed and its outcomes not yet written, its items hash recomputed."""
        doc = json.loads(json.dumps(EXAMPLES["base"]))
        doc["items"].update(items)
        doc["outcomes"] = None
        doc["items_sha256"] = c1.items_sha256(doc["items"])
        p = self.d / f"c1-{name}.json"
        p.write_text(json.dumps(doc))
        return p

    def test_the_onset_window_includes_its_ends_and_first_floor_t_takes_the_offset(self):
        # At 20 fps the window's ends, 0.5 s and 1.5 s around the first floor frame (t 1.0), are frames 10 and 30.
        time = dict(EXAMPLES["base"]["items"]["time"], fps=20)
        side = self.prep(self.dev, c1_path=self.variant("fps20", time=time, first_floor={"from": "first_floor_frame", "offset_s": 0.25}))
        fall = [r for r in self.rows(side) if r["sequence"] == "subject-02/Fall back"]
        self.assertEqual([r["label"] for r in fall], [-1] * 10 + [0] * 21 + [1] * 9)
        self.assertEqual({r["first_floor_t"] for r in fall}, {1.25}, "the first floor frame's t plus offset_s")

    def test_the_centre_crop_maps_the_band(self):
        g = rc.Geometry((720, 480), "centre-crop")
        self.assertEqual((g.band, g.top), (405, 37))
        self.assertEqual(g.box((0.5, 0.5, 1.0, 1.0)), [0.0, -37 * 180 / 405, 320.0, (480 - 37) * 180 / 405])
        p = rc.Geometry((720, 480), "pillarbox")
        self.assertEqual((p.inner, p.x0), (270, 25))
        with self.assertRaises(SystemExit):
            rc.Geometry((400, 180), "pillarbox")
        side = self.prep(self.dev, fit="centre-crop")
        self.assertEqual(json.loads((side / "prepared.json").read_text())["fit"], "centre-crop")

    def test_the_test_side_needs_the_complete_c1_and_passes_its_count(self):
        self.assertIn("items only", self.refused(self.test))
        self.assertIn("C1 chose pillarbox", self.refused(self.test, c1_path=self.c1, fit="centre-crop"))
        side = self.prep(self.test, c1_path=self.c1)
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            self.assertEqual(rc.main(["--check", str(side), "--c1", str(self.c1)]), 0, out.getvalue())
        self.assertIn("RV.2.1's counts pass", out.getvalue())
        self.assertIn("subject-03: 10 videos, 5 fall, 1 kneeling, 4 activity; 9 of the 9 not kneeling scored", out.getvalue())

    def test_lists_and_outputs_are_refused(self):
        self.assertIn("both sides", self.refused(["subject-02", "subject-01"]))
        self.assertIn("not CAUCAFall subjects", self.refused(["subject-11"]))
        self.assertIn("twice", self.refused(["subject-02", "subject-02"]))
        self.prep(["subject-02"], out="once")
        with self.assertRaises(SystemExit) as e:
            self.prep(["subject-02"], out="once")
        self.assertIn("exists", str(e.exception))

    def label(self, subject: int, act: str, i: int, text: str) -> None:
        j = ACTIVITIES.index(act)
        (self.root / f"Subject.{subject}" / act / f"c{j}s{subject}{i + 1:05d}.txt").write_text(text)

    def test_label_files_c1_cannot_read_are_refused(self):
        for text, words in (
            ("2 0.5 0.5 0.25 0.5\n", "the label value '2' is not in C1's label_map"),
            ("1 0.5 0.5 0.25 0.5\n0 0.4 0.4 0.1 0.1\n", "a label file with 2 lines, not one"),
            ("1 0.5 0.5 0.25\n", "4 values on its line"),
            ("1 1.5 0.5 0.25 0.5\n", "a box value outside 0..1"),
            ("1 0.5 x 0.25 0.5\n", "a box value that is not a number"),
        ):
            self.label(2, "Hop", 3, text)
            e = self.refused(self.dev)
            self.assertIn(words, e)
            self.assertIn("subject-02/Hop/c7s200004.txt", e, "the development side names the file")
        self.label(2, "Hop", 3, "1 0.5 0.5 0.25 0.5\n")
        # On the test side a refusal names the subject only.
        self.label(3, "Walk", 0, "2 0.5 0.5 0.25 0.5\n")
        e = self.refused(self.test, c1_path=self.c1)
        self.assertIn("subject-03 (a test subject: no video or file is named)", e)
        self.assertNotIn("Walk", e)
        self.assertNotIn(".txt", e)

    def test_an_empty_label_is_c1s_empty_label_and_a_video_left_unscored_is_refused(self):
        for i in range(OTHER_FRAMES):
            self.label(2, "Hop", i, "")
        side = self.prep(self.dev)
        hop = [r for r in self.rows(side) if r["sequence"] == "subject-02/Hop"]
        self.assertEqual({(r["raw_label"], r["label"], json.dumps(r["boxes"])) for r in hop}, {("", -1, "[]")}, "the example's empty_label: not_floor")
        doc = json.loads(json.dumps(EXAMPLES["base"]))
        doc["items"]["empty_label"], doc["outcomes"] = "not_scored", None
        doc["items_sha256"] = c1.items_sha256(doc["items"])
        other = self.d / "c1-not-scored.json"
        other.write_text(json.dumps(doc))
        self.assertIn("C1 leaves subject-02/Hop no scored frame and does not exclude it", self.refused(self.dev, c1_path=other))

    def test_kinds_frame_numbers_sizes_and_alpha_stop_it(self):
        (self.root / "Subject.7" / "Fall left").rename(self.root / "Subject.7" / "Tumble left")
        self.assertIn("development matches are not C1's listed dev_videos", self.refused(self.dev))
        (self.root / "Subject.7" / "Tumble left").rename(self.root / "Subject.7" / "Fall left")
        (self.root / "Subject.3" / "Walk").rename(self.root / "Subject.3" / "Fall kneel")
        self.assertIn("subject-03 (a test subject", self.refused(self.test, c1_path=self.c1))
        (self.root / "Subject.3" / "Fall kneel").rename(self.root / "Subject.3" / "Walk")
        a = self.root / "Subject.2" / "Walk"
        frame_png(a / "d6s200001.png", grey=True)  # the same digits as c6s200001
        (a / "d6s200001.txt").write_text("1 0.5 0.5 0.25 0.5\n")
        self.assertIn("subject-02/Walk: two frames with one number k", self.refused(self.dev))
        (a / "d6s200001.txt").rename(self.d / "moved-aside.txt")  # unpaired again: not a frame
        frame_png(self.root / "Subject.8" / "Sit down" / "c9s800003.png", grey=True, size=(28, 20))
        self.assertIn("a 28 x 20 frame among 30 x 20 ones", self.refused(self.dev))
        frame_png(self.root / "Subject.8" / "Sit down" / "c9s800003.png", grey=True, rgba_alpha=254)
        self.assertIn("subject-08/Sit down/c9s800003.png: a frame with transparency", self.refused(self.dev))

    def test_a_test_video_with_no_labelled_frame_stops_it(self):
        build_download(self.d / "other", unlabelled={(4, "Hop")})
        self.given = self.d / "other"
        self.assertIn("subject-04 (a test subject: no video or file is named): a video with no labelled frame", self.refused(self.test, c1_path=self.c1))

    def test_c1s_unlabelled_is_not_scored_as_amendment_3_fixes_it(self):
        e = self.refused(self.dev, c1_path=self.variant("unlabelled", unlabelled="not_floor"))
        self.assertIn("C1's unlabelled is not_floor: Amendment 3 fixes it as not_scored", e)

    def test_sorted_index_numbers_the_frames_in_name_order(self):
        # "c6s200010-a.png" comes before "c6s200010.png" by name ("-" < "."), after it by stem.
        a = self.root / "Subject.2" / "Walk"
        frame_png(a / "c6s200010-a.png", grey=True)
        (a / "c6s200010-a.txt").write_text("1 0.25 0.5 0.25 0.5\n")
        time = dict(EXAMPLES["base"]["items"]["time"], frame_number="sorted_index")
        side = self.prep(self.dev, c1_path=self.variant("sorted", time=time))
        walk = [r for r in self.rows(side) if r["sequence"] == "subject-02/Walk"]
        self.assertEqual([r["frame"] for r in walk], list(range(OTHER_FRAMES + 1)), "places from 0")
        # Its box's left edge: (0.25 - 0.125) * 30 px, x 9 into the 270 px pillarbox at x 25; the others' 126.25.
        self.assertEqual([r["boxes"][0][0] for r in walk], [126.25] * (OTHER_FRAMES - 1) + [58.75, 126.25])

    def test_a_declared_transparency_is_read_as_alpha(self):
        from PIL import Image

        p = self.root / "Subject.8" / "Sit down" / "c9s800003.png"
        rgb = Image.fromarray(np.full((SIZE[1], SIZE[0], 3), 100, np.uint8))
        rgb.save(p, transparency=(100, 100, 100))  # a colour key every pixel matches
        self.assertIn("subject-08/Sit down/c9s800003.png: a frame with transparency", self.refused(self.dev))
        pal = rgb.convert("P")
        pal.save(p, transparency=pal.getpixel((0, 0)))  # the palette entry every pixel uses
        self.assertIn("subject-08/Sit down/c9s800003.png: a frame with transparency", self.refused(self.dev))
        rgb.save(p, transparency=(1, 2, 3))  # a colour key no pixel matches: alpha 255 everywhere, opaque
        with Image.open(p) as img:
            self.assertIn("transparency", img.info)
        self.prep(self.dev, out="keyed")

    def test_a_file_that_cannot_be_read_is_refused_naming_on_the_test_side_the_subject_only(self):
        hop = self.root / "Subject.2" / "Hop" / "c7s200004.png"
        good = hop.read_bytes()
        hop.write_bytes(b"not a png")
        self.assertIn("subject-02/Hop/c7s200004.png: a file that cannot be read (UnidentifiedImageError", self.refused(self.dev))
        hop.write_bytes(good[: len(good) // 2])  # cut short: refused before anything is written, as refused() checks
        self.assertIn("subject-02/Hop/c7s200004.png: a file that cannot be read (", self.refused(self.dev))
        hop.write_bytes(good)
        (hop.parent / "c7s200004.txt").write_bytes(b"\xff 0.5 0.5 0.25 0.5\n")
        self.assertIn("subject-02/Hop/c7s200004.txt: a file that cannot be read (UnicodeDecodeError", self.refused(self.dev))
        self.label(2, "Hop", 3, "1 0.5 0.5 0.25 0.5\n")
        walk = self.root / "Subject.3" / "Walk"
        for name, data in (("c6s300002.png", b"not a png"), ("c6s300003.txt", b"\xff 0.5 0.5 0.25 0.5\n")):
            before = (walk / name).read_bytes()
            (walk / name).write_bytes(data)
            e = self.refused(self.test, c1_path=self.c1)
            self.assertIn("subject-03 (a test subject: no video or file is named): a file that cannot be read", e)
            for word in ("Walk", name, "c6s3", "Error", str(self.d)):
                self.assertNotIn(word, e)
            (walk / name).write_bytes(before)
        self.prep(self.test, out="readable", c1_path=self.c1)


@unittest.skipUnless(os.environ.get("CAUCAFALL_ROOT"), "CAUCAFALL_ROOT not set: the development folders are not read")
class DevelopmentFolders(unittest.TestCase):
    """The parsing on CAUCAFall's development subjects (RV.6 step 4): their label files and frames as the preparer
    reads them, by caucafall_files.sources and the layout rule. No test subject's folder is listed or opened."""

    def test_every_development_label_parses_and_the_unpaired_names_are_the_known_four(self):
        given = Path(os.environ["CAUCAFALL_ROOT"])
        _, wrapper, dirs, passed = rc.caucafall_files.layout(given)
        self.assertEqual((wrapper, len(passed)), ("Dataset CAUCAFall/CAUCAFall", 9))
        dev = {int(s.split("-")[1]) for s in c1.DEV}
        counts = Counter()
        unpaired = []
        for n in sorted(dev):
            for act in (p for p in rc.caucafall_files.entries(dirs[n]) if p.is_dir()):
                pairs, other = rc.caucafall_files.sources(act)
                self.assertEqual([png.name for png, _ in pairs], sorted(png.name for png, _ in pairs), f"{act.name}: name order is stem order here")
                numbers = [rc.frame_number(png.stem, "name_digits", i) for i, (png, _) in enumerate(pairs)]
                self.assertEqual(len(set(numbers)), len(numbers), act.name)
                for png, txt in pairs:
                    got = rc.read_label(txt.read_text(encoding="utf-8"))
                    self.assertIsInstance(got, tuple, f"{act.name}/{txt.name}: {got}")
                    counts[got[0]] += 1
                paired = {png.stem for png, _ in pairs}
                unpaired += [f"subject-{n:02d}/{act.name}/{p.name}" for p in sorted(act.iterdir()) if p.suffix == ".png" and p.stem not in paired]
        self.assertEqual(dict(counts), {"0": 5143, "1": 2604})
        self.assertEqual(unpaired, [
            "subject-02/Fall backwards/cas200091 - copia.png",
            "subject-05/Kneel/ars500236.png",
            "subject-08/Hop/sals800096.png",
            "subject-08/Pick up object/res800090.png",
        ])


if __name__ == "__main__":
    unittest.main()
