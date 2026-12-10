"""Tests for sync_web.py (run: python3 -m unittest discover -s tools/perception)."""

from __future__ import annotations

import contextlib
import io
import json
import shutil
import tempfile
import unittest
from pathlib import Path
from unittest import mock

import sync_web as s

ROOT = s.ROOT
DOC_TEXT = (ROOT / s.DOC).read_text(encoding="utf-8")


def copy_sources(dst: Path) -> None:
    """The files build() reads, copied into a scratch repository root."""
    for rel in [s.EVAL, s.DOC, s.TRACE, s.RESCORE, s.RESCORE_DOC, s.VAL_ONOFF, s.VAL_ONOFF_DOC, s.VAL_HEAD, s.VAL_HEAD_DOC, s.NOTE]:
        (dst / rel).parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(ROOT / rel, dst / rel)
    for p in (ROOT / s.MODELS).glob(f"{s.ROUNDS}_round*.json"):
        shutil.copyfile(p, dst / s.MODELS / p.name)
    for p in (ROOT / s.MODELS).glob("vigilnet_*"):
        shutil.copyfile(p, dst / s.MODELS / p.name)
    for p in (ROOT / "docs/results").glob(f"{s.ROUNDS}_round*.md"):
        shutil.copyfile(p, dst / "docs/results" / p.name)


def label_deployed(root: Path) -> None:
    """Label the re-score pages' rules-on rows "(deployed)" under `root`, as they were while the model they
    were scored with (M0) shipped; the repository's pages carry no label since phase C's data commit."""
    for doc in (s.RESCORE_DOC, s.VAL_ONOFF_DOC):
        p = root / doc
        text = p.read_text(encoding="utf-8")
        p.write_text(text.replace("| floor-exit rules on |", f"| floor-exit rules on {s.DEPLOYED_LABEL} |"), encoding="utf-8")


def name_trace(root: Path, sha_of_line) -> None:
    """Rewrite the trace under `root` with TRACE_MODEL_KEY on each line i for which sha_of_line(i) is not None,
    and without it on the others."""
    p = root / s.TRACE
    rows = [json.loads(line) for line in p.read_text(encoding="utf-8").splitlines() if line.strip()]
    for i, row in enumerate(rows):
        if sha_of_line(i) is not None:
            row[s.TRACE_MODEL_KEY] = sha_of_line(i)
        else:
            row.pop(s.TRACE_MODEL_KEY, None)
    p.write_text("".join(json.dumps(r, sort_keys=True, separators=(",", ":")) + "\n" for r in rows), encoding="utf-8")


def quiet(fn, *args, **kwargs):
    with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
        return fn(*args, **kwargs)


class ParseDoc(unittest.TestCase):
    def test_events_table(self):
        rows = {r["variant"]: r for r in s.parse_events(DOC_TEXT)}
        self.assertEqual(sorted(rows), ["fp32", "int8"])
        r = rows["int8"]
        # Read from the document, whatever model it reports (no typed scores).
        self.assertIsInstance(r["stateFrames"], int)
        self.assertGreater(r["stateFrames"], 0)
        self.assertLessEqual(r["bedExitsDetected"], r["trueBedExits"])
        self.assertIsInstance(r["stateAgreement"], float)

    def test_events_header_change_is_an_error(self):
        changed = DOC_TEXT.replace("| bed exits detected |", "| exits |", 1)
        with self.assertRaises(s.SourceError):
            s.parse_events(changed)

    def test_events_row_change_is_an_error(self):
        lines = DOC_TEXT.splitlines()
        at = lines.index(s.EVENTS_HEADING)
        row = next(i for i in range(at, len(lines)) if lines[i].startswith("| int8 |"))
        lines[row] = lines[row].replace(" frames)", ")")
        with self.assertRaises(s.SourceError):
            s.parse_events("\n".join(lines))

    def test_missing_heading_is_an_error(self):
        with self.assertRaises(s.SourceError):
            s.parse_events(DOC_TEXT.replace(s.EVENTS_HEADING, "### Events"))

    def test_falls_table_per_variant(self):
        rows = {r["variant"]: r for r in s.parse_falls(DOC_TEXT)}
        self.assertEqual(sorted(rows), ["fp32", "int8"])
        report = json.loads((ROOT / s.EVAL).read_bytes())
        # The JSON keeps the last (shipped, INT8) variant's falls: the table agrees with it.
        self.assertEqual(rows["int8"]["falls"], report["falls"]["falls"])
        self.assertIsInstance(rows["fp32"]["detected"], int)

    def test_falls_row_must_match_the_json(self):
        report = json.loads((ROOT / s.EVAL).read_bytes())
        rows = s.parse_falls(DOC_TEXT)
        s.check_falls(rows, report)
        last = report["variants"][-1]["variant"]
        bad = [{**r, "detected": r["detected"] - 1} if r["variant"] == last else r for r in rows]
        with self.assertRaises(s.SourceError):
            s.check_falls(bad, report)

    def test_cost_weights(self):
        self.assertEqual(s.parse_cost_weights(DOC_TEXT), {"missedFall": 10, "missedBedExit": 3, "falseEvent": 1})
        with self.assertRaises(s.SourceError):
            s.parse_cost_weights(DOC_TEXT.replace("cost = 10 ×", "cost = ten ×"))

    def test_night_rules(self):
        # Every rule the disclosure names, not only the two validation turned off (audit E-07).
        self.assertEqual(len(s.parse_night_rules(DOC_TEXT)), len(s.NIGHT_RULES))
        with self.assertRaises(s.SourceError):
            s.parse_night_rules("no such sentence")
        with self.assertRaises(s.SourceError):
            s.parse_night_rules(DOC_TEXT.replace("joint-based floor placement", "placement"))

    def test_night_rules_still_on_in_the_frozen_configuration(self):
        self.assertEqual(
            s.parse_night_rules_on(DOC_TEXT), ["posture-family split", "head split", "walker adjacency", "aid hold"]
        )
        with self.assertRaises(s.SourceError):
            s.parse_night_rules_on("no configuration")


class Rounds(unittest.TestCase):
    W = {"missedFall": 10, "missedBedExit": 3, "falseEvent": 1}
    ROW = {
        "configuration": "candidate (x)",
        "stateAgreement": 0.7,
        "falls": 20,
        "fallsDetected": 17,
        "falseFalls": 2,
        "trueBedExits": 40,
        "bedExitsDetected": 27,
        "falseBedExits": 0,
        "falseWithoutAid": 8,
        "medianTimeToDetectS": 0.8,
    }

    def test_cost_from_declared_weights(self):
        # 3 missed falls × 10 + 13 missed exits × 3 + 10 false events = 79 (round 1's candidate).
        self.assertEqual(s.cost_of(self.ROW, self.W), 79)

    def test_stated_cost_must_match(self):
        r = s.build_round(2, Path("x.json"), [{**self.ROW, "cost": 79}], self.W, [])
        self.assertTrue(r["configurations"][0]["costStated"])
        with self.assertRaises(s.SourceError):
            s.build_round(2, Path("x.json"), [{**self.ROW, "cost": 78}], self.W, [])

    def test_night_rule_tag_and_one_candidate(self):
        rows = [self.ROW, {**self.ROW, "configuration": "floor gate 0.9 m"}]
        r = s.build_round(1, Path("x.json"), rows, self.W, ["floor gate"])
        self.assertEqual([c["nightRule"] for c in r["configurations"]], [None, "floor gate"])
        with self.assertRaises(s.SourceError):
            s.build_round(1, Path("x.json"), [{**self.ROW, "configuration": "other"}], self.W, [])

    def test_real_rounds_numbered_and_costed(self):
        rounds = s.round_files(ROOT)
        self.assertEqual([n for n, _ in rounds], list(range(1, len(rounds) + 1)))
        self.assertGreaterEqual(len(rounds), 2)


class Trace(unittest.TestCase):
    def test_summary(self):
        lines = [
            json.dumps({"sequence": "a", "frame": 1, "label": -1, "resident_state": "OutOfView",
                        "people": [{"role": "Staff", "posture": "Walking"}] * 3}),
            "",
            json.dumps({"sequence": "b", "frame": 7, "label": 1, "resident_state": "LyingInBed",
                        "people": [{"role": "Resident", "posture": "LyingOnFloor"}]}),
        ]
        t = s.summarize_trace(lines)
        self.assertEqual((t["steps"], t["sequences"], t["detections"]), (2, 2, 4))
        self.assertEqual(t["peoplePerStepMedian"], 2.0)
        self.assertEqual(t["peoplePerStep"], [{"people": 1, "steps": 1}, {"people": 3, "steps": 1}])
        self.assertEqual(t["detectionsByRole"], [{"role": "Resident", "count": 1}, {"role": "Staff", "count": 3}])

    def test_field_missing_is_an_error(self):
        with self.assertRaises(s.SourceError):
            s.summarize_trace([json.dumps({"sequence": "a", "people": []})])
        with self.assertRaises(s.SourceError):
            s.summarize_trace([])


class Rescore(unittest.TestCase):
    def test_the_rescore_beside_the_published_row(self):
        r = s.build_rescore((ROOT / s.RESCORE).read_bytes())
        self.assertEqual(r["source"], s.RESCORE.as_posix())
        for v in r["variants"]:
            for side in ("off", "on"):
                self.assertEqual(sorted(v[side]), sorted(s.RESCORE_TALLY))
            self.assertEqual(v["framesDiffer"], v["onRightOffWrong"] + v["offRightOnWrong"] + v["bothWrong"])

    def test_the_validation_round_as_the_protocol_reads_it(self):
        w = {"missedFall": 10, "missedBedExit": 3, "falseEvent": 1}
        row = lambda name, aid, agree: {"configuration": name, "falls": 30, "fallsDetected": 30, "trueBedExits": 60,
                                        "bedExitsDetected": 60, "falseFalls": 0, "falseBedExits": 0, "falseWithoutAid": aid,
                                        "stateAgreement": agree}
        cand, off = "candidate (current defaults)", "floor-exit rule off"
        v = s.protocol_verdict([row(cand, 11, 0.823), row(off, 13, 0.832), row("placement Joints", 10, 0.824)], w)
        self.assertTrue(v["keepsFloorExit"], "cheaper with the rules")
        self.assertFalse(v["fixedPoint"])
        self.assertEqual((v["bestChange"]["configuration"], v["bestChange"]["cost"]), ("placement Joints", 10))
        self.assertTrue(s.protocol_verdict([row(cand, 11, 0.81), row(off, 11, 0.80)], w)["keepsFloorExit"], "a cost tie goes to the state agreement")
        tie = s.protocol_verdict([row(cand, 11, 0.80), row(off, 11, 0.80)], w)
        self.assertFalse(tie["keepsFloorExit"], "a full tie goes to the original choice, the rules off")
        self.assertTrue(tie["fixedPoint"], "an equal change is not a step")
        self.assertFalse(s.protocol_verdict([row(cand, 11, 0.80), row(off, 13, 0.80), row("head split at 7 cells", 11, 0.81)], w)["fixedPoint"])
        with self.assertRaises(s.SourceError):
            s.protocol_verdict([row(cand, 11, 0.8)], w)

    def test_the_rounds_page_must_be_made_at_a_clean_commit(self):
        sha = "ab" * 32
        page = lambda tail: f"# Perception post-processing: validation\n\nProvenance: `vigil_perception_eval --validate` at commit abc1234{tail}; model `m` sha256 0; episode frames sha256 {sha}; dataset.json sha256 1.\n"
        self.assertEqual(s.page_commit(page(""), s.VAL_HEAD_DOC), "abc1234")
        self.assertEqual(s.page_frames(page(""), s.VAL_HEAD_DOC), sha)
        with self.assertRaises(s.SourceError):
            s.page_commit(page(" with uncommitted changes"), s.VAL_HEAD_DOC)
        with self.assertRaises(s.SourceError):
            s.page_commit("# Perception post-processing: validation\n", s.VAL_HEAD_DOC)
        with self.assertRaises(s.SourceError):
            s.page_frames(page("").replace("episode frames", "frames"), s.VAL_HEAD_DOC)

    def test_the_doc_states_the_note_word_for_word(self):
        note = {"floorExit": {"short": "s", "full": "Fact one."}, "split": {"short": "s", "full": "Fact two."}}
        s.note_missing(note, "> **Disclosure.**\n>\n> Fact one.\n>\n> Fact two.\n")
        with self.assertRaises(s.SourceError):
            s.note_missing(note, "> Fact one.\n> Fact 2.\n")

    def test_frames_scored_only_when_checked_at_the_runs_commit(self):
        source = {"renderedAt": "d6e42e6", "sha256": "ab" * 32, "checkedAt": "abc1234", "checkedEpisodes": ["ep00"], "checkedFrames": 265, "identical": True}
        doc = lambda **f: {"commit": "abc1234", "frameSource": {**source, **f}}
        self.assertEqual(s.frame_source(doc(), s.RESCORE)["renderedAt"], "d6e42e6")
        for bad in (doc(identical=False), doc(checkedAt="another"), doc(checkedEpisodes=[]), {"commit": "abc1234"}):
            with self.assertRaises(s.SourceError):
                s.frame_source(bad, s.RESCORE)

    def test_the_validation_head_from_the_repository(self):
        w = s.parse_cost_weights(DOC_TEXT)
        rescore = s.build_rescore((ROOT / s.RESCORE).read_bytes())
        rows = json.loads((ROOT / s.VAL_HEAD).read_bytes())
        head_md = (ROOT / s.VAL_HEAD_DOC).read_text(encoding="utf-8")
        onoff = (ROOT / s.VAL_ONOFF).read_bytes()
        v = s.build_validation_head(rows, head_md, onoff, w, rescore["commit"])
        self.assertEqual(v["commit"], rescore["commit"])
        self.assertEqual([r["cost"] for r in (v["candidate"], v["floorExitOff"])],
                         [r["cost"] for r in rows if r["configuration"] in (v["candidate"]["configuration"], "floor-exit rule off")])
        with self.assertRaises(s.SourceError):
            s.build_validation_head(rows, head_md, onoff, w, "another")

    def test_a_missing_field_or_another_set_is_an_error(self):
        doc = json.loads((ROOT / s.RESCORE).read_bytes())
        del doc["variants"][0]["on"]["falseWithoutAid"]
        with self.assertRaises(s.SourceError):
            s.build_rescore(json.dumps(doc).encode())
        doc = json.loads((ROOT / s.RESCORE).read_bytes())
        doc["set"] = "val"
        with self.assertRaises(s.SourceError):
            s.build_rescore(json.dumps(doc).encode())


class Report(unittest.TestCase):
    def test_deterministic_and_complete(self):
        a, b = s.build(ROOT), s.build(ROOT)
        self.assertEqual(a, b)
        report = json.loads(a)
        self.assertEqual(report["generator"], s.GENERATOR)
        paths = [x["path"] for x in report["sources"]]
        self.assertIn(s.EVAL.as_posix(), paths)
        self.assertIn(s.DOC.as_posix(), paths)
        self.assertEqual(report["eval"], json.loads((ROOT / s.EVAL).read_bytes()))
        self.assertEqual([m["variant"] for m in report["models"]], [v["variant"] for v in report["eval"]["variants"]])
        self.assertTrue(all(m["bytes"] > 0 for m in report["models"]))

    def test_check_write_and_stale(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / s.MODELS).mkdir(parents=True)
            (root / "docs/results").mkdir(parents=True)
            copy_sources(root)
            self.assertEqual(quiet(s.main, ["--check"], root=root), 1)  # missing
            self.assertEqual(quiet(s.main, [], root=root), 0)  # written
            self.assertEqual(quiet(s.main, ["--check"], root=root), 0)  # matches
            doc = root / s.DOC
            doc.write_text(doc.read_text(encoding="utf-8") + "\n", encoding="utf-8")
            self.assertEqual(quiet(s.main, ["--check"], root=root), 1)  # a source changed

    def test_missing_source_is_an_error(self):
        with tempfile.TemporaryDirectory() as tmp:
            self.assertEqual(quiet(s.main, ["--check"], root=Path(tmp)), 1)

    def test_the_root_flag_reads_and_writes_that_tree_only(self):
        # The gate runs HEAD's copy of this tool on a patched tree with --root: every source is
        # read, and the report written, under the given root, never under this tool's own tree.
        own = ROOT / s.OUT
        own_before = own.read_bytes() if own.exists() else None
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / s.MODELS).mkdir(parents=True)
            (root / "docs/results").mkdir(parents=True)
            copy_sources(root)
            self.assertEqual(quiet(s.main, ["--check", "--root", str(root)]), 1)  # missing there
            self.assertEqual(quiet(s.main, ["--root", str(root)]), 0)  # written there
            self.assertTrue((root / s.OUT).exists())
            self.assertEqual(quiet(s.main, ["--check", "--root", str(root)]), 0)  # matches there
            doc = root / s.DOC
            doc.write_text(doc.read_text(encoding="utf-8") + "\n", encoding="utf-8")
            self.assertEqual(quiet(s.main, ["--check", "--root", str(root)]), 1)  # its source changed
        self.assertEqual(own.read_bytes() if own.exists() else None, own_before)  # own tree untouched


class DeployedModel(unittest.TestCase):
    """E-18: a score the site presents as the shipped model's names the shipped file's sha256."""

    def scratch(self, tmp: str) -> Path:
        root = Path(tmp)
        (root / s.MODELS).mkdir(parents=True)
        (root / "docs/results").mkdir(parents=True)
        copy_sources(root)
        return root

    def set_json(self, path: Path, edit) -> None:
        doc = json.loads(path.read_bytes())
        edit(doc)
        path.write_text(json.dumps(doc, indent=1), encoding="utf-8")

    def test_the_repository_passes_and_its_report_is_unchanged(self):
        # 1. Today the shipped model is the scored one (M1): the check passes, the report is the committed one.
        committed = (ROOT / s.OUT).read_bytes()
        self.assertEqual(s.build(ROOT), committed)

    def test_another_shipped_int8_than_the_scored_one_fails(self):
        # 2. Claim 1: the shipped int8 replaced by other bytes; perception_eval.json still names the old one.
        with tempfile.TemporaryDirectory() as tmp:
            root = self.scratch(tmp)
            onnx = root / s.MODELS / "vigilnet_int8.onnx"
            onnx.write_bytes(onnx.read_bytes() + b"\0")
            with self.assertRaises(s.SourceError) as e:
                s.build(root)
            self.assertIn(s.EVAL.as_posix(), str(e.exception))
            self.assertIn(s.sha256_bytes(onnx.read_bytes()), str(e.exception))

    def test_a_deployed_labelled_row_under_another_model_fails(self):
        # 3. Claim 2: the "(deployed)" int8 row of the validation page, whose source names another sha.
        with tempfile.TemporaryDirectory() as tmp:
            root = self.scratch(tmp)
            label_deployed(root)
            self.assertIn(s.DEPLOYED_LABEL, (root / s.VAL_ONOFF_DOC).read_text(encoding="utf-8"))

            def other(doc):
                for v in doc["variants"]:
                    if v["variant"] == "int8":
                        v["modelSha256"] = "0" * 64

            self.set_json(root / s.VAL_ONOFF, other)
            with self.assertRaises(s.SourceError) as e:
                s.build(root)
            self.assertIn(s.VAL_ONOFF_DOC.as_posix(), str(e.exception))
            self.assertIn("0" * 64, str(e.exception))

    def test_a_source_feeding_the_report_under_another_model_fails_without_any_label(self):
        # The output level: the test re-score's int8 under another sha, every "(deployed)" label removed.
        with tempfile.TemporaryDirectory() as tmp:
            root = self.scratch(tmp)
            for doc in (s.RESCORE_DOC, s.VAL_ONOFF_DOC):
                p = root / doc
                p.write_text(p.read_text(encoding="utf-8").replace(s.DEPLOYED_LABEL, ""), encoding="utf-8")

            def other(doc):
                for v in doc["variants"]:
                    if v["variant"] == "int8":
                        v["modelSha256"] = "1" * 64

            self.set_json(root / s.RESCORE, other)
            with self.assertRaises(s.SourceError) as e:
                s.build(root)
            self.assertIn(s.RESCORE.as_posix(), str(e.exception))
            self.assertNotIn(s.RESCORE_DOC.as_posix(), str(e.exception), "no label was involved")
            self.assertIn("1" * 64, str(e.exception))

    def test_a_dated_record_without_the_label_passes(self):
        # 4. A dated record: no "(deployed)" label and no source of the report's fields names the shipped model
        # differently. The label alone, on a page whose source matches, raises nothing.
        with tempfile.TemporaryDirectory() as tmp:
            root = self.scratch(tmp)
            p = root / s.VAL_ONOFF_DOC
            p.write_text(p.read_text(encoding="utf-8").replace(s.DEPLOYED_LABEL, ""), encoding="utf-8")
            report = json.loads((root / s.EVAL).read_bytes())
            models = s.build_models(root, ["fp32", "int8"], report["spec"], [])
            s.check_deployed(root, report, models, {s.RESCORE: (root / s.RESCORE).read_bytes(), s.VAL_ONOFF: (root / s.VAL_ONOFF).read_bytes()}, s.trace_model(root))

    def test_no_field_is_exempt_and_the_repositorys_trace_names_the_shipped_int8(self):
        # The engineering review's guard: a new exemption needs its own reviewed change. Phase C's data commit
        # regenerated the trace with the shipped int8 and removed urFallTrace's exemption.
        self.assertEqual(s.UNBOUND, frozenset())
        self.assertEqual(s.unbound_notes(), [])
        shipped = s.sha256_bytes((ROOT / s.MODELS / "vigilnet_int8.onnx").read_bytes())
        self.assertEqual(s.trace_model(ROOT), shipped)
        with tempfile.TemporaryDirectory() as tmp:
            root = self.scratch(tmp)
            out = io.StringIO()
            with contextlib.redirect_stdout(out), contextlib.redirect_stderr(io.StringIO()):
                s.main(["--check"], root=root)
            self.assertNotIn("unbound", out.getvalue())


class TraceModel(unittest.TestCase):
    """urFallTrace is bound: its trace must name the shipped int8 on every line."""

    scratch = DeployedModel.scratch

    def name_trace(self, root: Path, sha_of_line) -> None:
        name_trace(root, sha_of_line)

    def test_a_trace_naming_the_shipped_int8_is_bound(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.scratch(tmp)
            shipped = s.sha256_bytes((root / s.MODELS / "vigilnet_int8.onnx").read_bytes())
            self.name_trace(root, lambda i: shipped)
            report = json.loads(s.build(root))
            self.assertEqual(report["urFallTrace"]["modelSha256"], shipped)
            self.assertEqual(s.unbound_notes(root), [], "bound: no note")
            out = io.StringIO()
            with contextlib.redirect_stdout(out), contextlib.redirect_stderr(io.StringIO()):
                s.main(["--check"], root=root)
            self.assertNotIn("urFallTrace: unbound", out.getvalue())

    def test_a_trace_naming_another_model_fails(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.scratch(tmp)
            shipped = s.sha256_bytes((root / s.MODELS / "vigilnet_int8.onnx").read_bytes())
            self.name_trace(root, lambda i: "0" * 64)
            with self.assertRaises(s.SourceError) as e:
                s.build(root)
            for part in (s.TRACE.as_posix(), "0" * 64, shipped):
                self.assertIn(part, str(e.exception))

    def test_a_trace_naming_a_model_on_some_lines_or_two_models_fails(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.scratch(tmp)
            shipped = s.sha256_bytes((root / s.MODELS / "vigilnet_int8.onnx").read_bytes())
            self.name_trace(root, lambda i: shipped if i == 0 else None)
            with self.assertRaises(s.SourceError) as e:
                s.build(root)
            self.assertIn(s.TRACE.as_posix(), str(e.exception))
            self.name_trace(root, lambda i: shipped if i else "0" * 64)
            with self.assertRaises(s.SourceError):
                s.build(root)

    def test_a_trace_naming_no_model_fails(self):
        # No exemption since phase C's data commit: a trace without TRACE_MODEL_KEY on any line fails.
        with tempfile.TemporaryDirectory() as tmp:
            root = self.scratch(tmp)
            self.name_trace(root, lambda i: None)
            self.assertEqual(s.unbound_notes(root), [])
            with self.assertRaises(s.SourceError) as e:
                s.build(root)
            self.assertIn(s.TRACE.as_posix(), str(e.exception))


class DatedRecord(unittest.TestCase):
    """`rescore` kept as a dated record of M0 once another model ships: marked "dated", exempt by name."""

    scratch = DeployedModel.scratch
    set_json = DeployedModel.set_json

    def swap(self, root: Path, labels: bool = False) -> dict:
        """Ship other bytes for both variants and re-score `eval` and the trace under the new int8, as the M1 swap
        does; the re-score pages' rows labelled "(deployed)" again if `labels`. Returns the new shas."""
        new = {}
        for v in ("fp32", "int8"):
            onnx = root / s.MODELS / f"vigilnet_{v}.onnx"
            onnx.write_bytes(onnx.read_bytes() + b"\0")
            new[v] = s.sha256_bytes(onnx.read_bytes())
        self.set_json(root / s.EVAL, lambda doc: doc["spec"].__setitem__("modelSha256", new["int8"]))
        name_trace(root, lambda i: new["int8"])
        if labels:
            label_deployed(root)
        return new

    def test_the_dated_exemption_is_exactly_rescore_under_m0(self):
        # The engineering review's guard, as for UNBOUND: a new exemption needs its own reviewed change.
        self.assertEqual(s.DATED, frozenset({"rescore"}))
        self.assertEqual(
            s.DATED_MODEL,
            {
                "model": "M0",
                "modelSha256": {
                    "fp32": "ad58e04de2112d0fc4ec569789e87ec0bf26b9a9af116c8b6b16f035a7241293",
                    "int8": "afb194527efa58dcccda418a5d7d10a08754b6879892c993c8c84da39d69ba30",
                },
            },
        )

    def test_a_dated_m0_record_is_published_with_its_marker(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.scratch(tmp)
            self.swap(root)
            report = json.loads(s.build(root))
            self.assertEqual(report["rescore"]["dated"], s.DATED_MODEL)

    def test_a_dated_record_still_labelled_deployed_fails(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.scratch(tmp)
            self.swap(root, labels=True)
            with self.assertRaises(s.SourceError) as e:
                s.build(root)
            self.assertIn(s.VAL_ONOFF_DOC.as_posix(), str(e.exception))

    def test_a_partly_dated_rescore_fails(self):
        # The test re-score's fp32 under the new shipped fp32, its int8 still M0's: neither shipped nor dated.
        with tempfile.TemporaryDirectory() as tmp:
            root = self.scratch(tmp)
            new = self.swap(root)

            def fp32_new(doc):
                for v in doc["variants"]:
                    if v["variant"] == "fp32":
                        v["modelSha256"] = new["fp32"]

            self.set_json(root / s.RESCORE, fp32_new)
            with self.assertRaises(s.SourceError) as e:
                s.build(root)
            self.assertIn(s.RESCORE.as_posix(), str(e.exception))

    def test_a_record_of_another_model_than_m0_is_not_dated(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.scratch(tmp)
            self.swap(root)

            def other(doc):
                for v in doc["variants"]:
                    if v["variant"] == "int8":
                        v["modelSha256"] = "2" * 64

            self.set_json(root / s.VAL_ONOFF, other)
            with self.assertRaises(s.SourceError) as e:
                s.build(root)
            self.assertIn("2" * 64, str(e.exception))

    def test_without_the_exemption_a_dated_record_fails(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.scratch(tmp)
            self.swap(root)
            with mock.patch.object(s, "DATED", frozenset()):
                with self.assertRaises(s.SourceError) as e:
                    s.build(root)
            self.assertIn(s.RESCORE.as_posix(), str(e.exception))


if __name__ == "__main__":
    unittest.main()
