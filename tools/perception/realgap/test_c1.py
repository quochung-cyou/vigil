"""Self-test of c1.py, Amendment C1's file (RV.11): its schema as the text states it, its rules, and the CAUCAFall readers' refusal."""

import json
import os
import re
import tempfile
import unittest
from pathlib import Path

import c1
import frames as fr

HERE = Path(__file__).resolve().parent
TEXT = HERE.parents[2] / "docs" / "results" / "perception_realvideo_preregistration.md"
EXAMPLES = json.loads((HERE / "c1_examples.json").read_text())


def example(name: str) -> dict:
    return c1.expand(EXAMPLES["base"], next(x for x in EXAMPLES["valid"] + EXAMPLES["invalid"] if x["name"] == name))


class Schema(unittest.TestCase):
    def test_the_texts_schema_block_is_the_schema_file(self):
        text = TEXT.read_text()
        start = text.index("#### The C1 file's schema")
        block = re.search(r"```json\n(.*?)\n[ ]*```", text[start:], re.S)
        self.assertIsNotNone(block, "RV.11 holds the schema in a json block")
        self.assertEqual(json.loads(block.group(1)), c1.SCHEMA)

    def test_the_valid_examples_pass(self):
        for x in EXAMPLES["valid"]:
            doc = c1.expand(EXAMPLES["base"], x)
            self.assertEqual(c1.errors(doc), [], x["name"])
            self.assertEqual(doc["outcomes"] is not None, x["complete"], x["name"])

    def test_each_invalid_example_breaks_exactly_the_rule_it_names(self):
        for x in EXAMPLES["invalid"]:
            errs = c1.errors(c1.expand(EXAMPLES["base"], x))
            self.assertEqual(c1.rules_broken(errs), {x["rule"]}, f"{x['name']}: {errs}")
            self.assertTrue(any(x["error"] in e for e in errs), f"{x['name']}: {errs}")

    def test_without_rule_1_as_the_rust_validator_checks(self):
        """R1's validator skips rule 1: the python_only example is the only one that then passes; every other
        invalid example still breaks its rule."""
        for x in EXAMPLES["invalid"]:
            broken = c1.rules_broken(c1.errors(c1.expand(EXAMPLES["base"], x), skip=frozenset({1})))
            if x.get("python_only"):
                self.assertEqual((x["rule"], broken), ("rule 1", set()), x["name"])
            else:
                self.assertEqual(broken, {x["rule"]}, x["name"])
        self.assertEqual([x["name"] for x in EXAMPLES["invalid"] if x.get("python_only")], ["wrong items sha256"])

    def test_every_example_is_consistent(self):
        """Paths disjoint, items_sha256 the items' own (but in the python_only one), and the report says so."""
        for r in c1.example_report(EXAMPLES):
            self.assertTrue(r["ok"], r)
        for x in EXAMPLES["valid"] + EXAMPLES["invalid"]:
            self.assertTrue(c1.paths_disjoint(x), x["name"])
        self.assertFalse(c1.paths_disjoint({"set": {"/items/time": {}, "/items/time/fps": 1}}))
        self.assertFalse(c1.paths_disjoint({"set": {"/outcomes": None}, "remove": ["/outcomes/sources"]}))
        self.assertTrue(c1.paths_disjoint({"set": {"/items_sha256": "x", "/items/time/fps": 1}}))

    def test_expand_sets_and_removes_without_touching_the_base(self):
        before = json.dumps(EXAMPLES["base"], sort_keys=True)
        d = c1.expand(EXAMPLES["base"], {"set": {"/items/time/fps": 25, "/items/new": 1, "/items/falls/dev_videos/0": "x"}, "remove": ["/outcomes/sources", "/items/excluded/videos/0"]})
        self.assertEqual((d["items"]["time"]["fps"], d["items"]["new"], d["items"]["falls"]["dev_videos"][0]), (25, 1, "x"))
        self.assertNotIn("sources", d["outcomes"])
        self.assertEqual(d["items"]["excluded"]["videos"], [])
        self.assertEqual(json.dumps(EXAMPLES["base"], sort_keys=True), before)


class Sources(unittest.TestCase):
    """The outcomes' numbers against the outputs that produced them (New 5)."""

    def setUp(self):
        work = os.environ.get("REALGAP_WORK")
        if not work:
            self.skipTest("REALGAP_WORK not set")
        self.tmp = tempfile.TemporaryDirectory(dir=work)
        self.d = Path(self.tmp.name)
        self.doc = example("complete, pillarbox, alarm")
        out = self.doc["outcomes"]
        self.prep = {"schema": "vigil-realvideo-prep-check-v1", "c1_items_sha256": self.doc["items_sha256"], "fit": "pillarbox", "subjects": list(c1.DEV), "prep_check": out["prep_check"]["pillarbox"]}
        self.rules = {"schema": "vigil-realvideo-dev-rules-v1", "c1_items_sha256": self.doc["items_sha256"], "subjects": list(c1.DEV), "c3_dev": out["c3_dev"], "c4_dev": out["c4_dev"]}

    def tearDown(self):
        self.tmp.cleanup()

    def write(self, name: str, obj: dict) -> str:
        p = self.d / name
        p.write_text(json.dumps(obj))
        return c1.file_sha256(p)

    def name_sources(self):
        self.doc["outcomes"]["sources"] = {"prep_check": {"pillarbox": self.write("prep.json", self.prep), "centre-crop": None}, "dev_rules": self.write("rules.json", self.rules)}

    def test_matching_outputs_pass(self):
        self.name_sources()
        self.assertEqual(c1.source_errors(self.doc, self.d), [])

    def test_a_typed_number_that_is_not_the_outputs_fails(self):
        self.name_sources()
        self.doc["outcomes"]["c3_dev"] = dict(self.doc["outcomes"]["c3_dev"], oracle_alarm=17)
        self.assertTrue(any("counts are not" in e for e in c1.source_errors(self.doc, self.d)))
        self.doc = example("complete, pillarbox, alarm")
        self.name_sources()
        self.doc["outcomes"]["prep_check"]["pillarbox"]["median_area"] = 0.04
        self.assertTrue(any("numbers are not" in e for e in c1.source_errors(self.doc, self.d)))

    def test_a_missing_or_foreign_output_fails(self):
        self.name_sources()
        self.doc["outcomes"]["sources"]["dev_rules"] = "4" * 64
        self.assertTrue(any("no file" in e for e in c1.source_errors(self.doc, self.d)))
        self.rules["c1_items_sha256"] = "5" * 64
        self.doc["outcomes"]["sources"]["dev_rules"] = self.write("rules2.json", self.rules)
        self.assertTrue(any("other C1 items" in e for e in c1.source_errors(self.doc, self.d)))
        self.rules = {"schema": "something else"}
        self.doc["outcomes"]["sources"]["dev_rules"] = self.write("rules3.json", self.rules)
        self.assertTrue(any("is not a vigil-realvideo-dev-rules-v1 file" in e for e in c1.source_errors(self.doc, self.d)))

    def test_the_command_checks_sources(self):
        self.name_sources()
        f = self.d / "c1.json"
        f.write_text(json.dumps(self.doc))
        self.assertEqual(c1.main(["check", str(f), "--complete", "--sources", str(self.d)]), 0)
        self.doc["outcomes"]["c4_dev"] = {"videos_scored": 16, "b0_alarm": 14}
        f.write_text(json.dumps(self.doc))
        self.assertEqual(c1.main(["check", str(f), "--complete", "--sources", str(self.d)]), 1)

    def test_the_items_hash_is_canonical(self):
        d = example("items only")
        reordered = dict(reversed(list(d["items"].items())))
        self.assertEqual(c1.items_sha256(reordered), d["items_sha256"])
        d["items"]["time"]["fps"] = 25
        self.assertNotEqual(c1.items_sha256(d["items"]), d["items_sha256"])

    def test_rounding_up(self):
        self.assertTrue(c1.at_least(15, 20, 3, 4) and not c1.at_least(14, 20, 3, 4))
        self.assertTrue(c1.at_least(15, 19, 3, 4) and not c1.at_least(14, 19, 3, 4))  # 14.25 rounds up to 15
        self.assertTrue(c1.at_least(8, 15, 1, 2) and not c1.at_least(7, 15, 1, 2))


class Readers(unittest.TestCase):
    """Every CAUCAFall reader here refuses to run without a valid C1 whose items prepared the set."""

    def setUp(self):
        work = os.environ.get("REALGAP_WORK")
        if not work:
            self.skipTest("REALGAP_WORK not set")
        self.tmp = tempfile.TemporaryDirectory(dir=work)
        self.d = Path(self.tmp.name)
        self.full = example("complete, pillarbox, alarm")
        self.c1 = self.d / "c1.json"
        self.c1.write_text(json.dumps(self.full))
        self.items_only = self.d / "c1-items.json"
        self.items_only.write_text(json.dumps(example("items only")))
        self.set = self.d / "caucafall-dev"
        self.set.mkdir()
        rows = [{"subject": "subject-02", "sequence": "subject-02/Act 1", "activity": "Act 1", "frame": k, "t": k / 23, "label": -1, "boxes": [[10, 10, 40, 80]]} for k in range(2)]
        (self.set / "index.jsonl").write_text("".join(json.dumps(r) + "\n" for r in rows))
        (self.set / "frames.u8").write_bytes(bytes(2 * fr.W * fr.H))
        self.prep(self.full["items_sha256"], "pillarbox")

    def tearDown(self):
        self.tmp.cleanup()

    def prep(self, sha: str, fit: str, **more):
        doc = {"dataset": "CAUCAFall", "c1_items_sha256": sha, "fit": fit, "subjects": ["subject-02"]} | more
        (self.set / "prepared.json").write_text(json.dumps(doc))

    def refused(self, fn, *args):
        with self.assertRaises(SystemExit) as e:
            fn(*args)
        self.assertTrue(str(e.exception).startswith("refused:"), str(e.exception))
        return str(e.exception)

    def test_for_set(self):
        self.assertIn("--c1 FILE", self.refused(c1.for_set, None, self.set))
        self.assertIn("items only", self.refused(c1.for_set, self.items_only, self.set))
        self.assertEqual(c1.for_set(self.c1, self.set)["items_sha256"], self.full["items_sha256"])
        self.assertEqual(c1.for_set(self.items_only, self.set, False)["outcomes"], None)  # the preparer's and the oracle's state
        self.prep("0" * 64, "pillarbox")
        self.assertIn("prepared with C1 items", self.refused(c1.for_set, self.c1, self.set))
        self.prep(self.full["items_sha256"], "centre-crop")
        self.assertIn("fit", self.refused(c1.for_set, self.c1, self.set))
        bad = self.d / "bad.json"
        bad.write_text(json.dumps(example("wrong items sha256")))
        self.assertIn("not a valid C1 file", self.refused(c1.for_set, bad, self.set))

    def test_a_test_side_set_must_be_the_files_its_prepared_json_names(self):
        """On the test side every reader refuses, before anything is read, a set whose index.jsonl or frames.u8 is
        not the file prepared.json names, or that names none; the development side records, it does not refuse."""
        named = {"index_sha256": c1.file_sha256(self.set / "index.jsonl"), "frames_sha256": c1.file_sha256(self.set / "frames.u8")}
        self.prep(self.full["items_sha256"], "pillarbox", subjects=["subject-01"], **named)
        self.assertEqual(c1.for_set(self.c1, self.set)["items_sha256"], self.full["items_sha256"])
        for key, file in (("index_sha256", "index.jsonl"), ("frames_sha256", "frames.u8")):
            self.prep(self.full["items_sha256"], "pillarbox", subjects=["subject-01"], **(named | {key: "0" * 64}))
            self.assertIn(f"{file} (sha256 {named[key]}, prepared.json names {'0' * 64})", self.refused(c1.for_set, self.c1, self.set))
            self.prep(self.full["items_sha256"], "pillarbox", subjects=["subject-01"], **{k: v for k, v in named.items() if k != key})
            self.assertIn(f"{file} (prepared.json names no {key})", self.refused(c1.for_set, self.c1, self.set))
        # A changed file, a set that names no subjects, and one holding both sides count as the test side.
        self.prep(self.full["items_sha256"], "pillarbox", subjects=["subject-01"], **named)
        (self.set / "frames.u8").write_bytes(bytes(2 * fr.W * fr.H - 1) + b"\x01")
        self.assertIn("frames.u8 (sha256 ", self.refused(c1.for_set, self.c1, self.set))
        for subjects in ([], ["subject-02", "subject-03"]):
            self.prep(self.full["items_sha256"], "pillarbox", subjects=subjects, **named)
            self.assertIn("test-side set", self.refused(c1.for_set, self.c1, self.set))
        # The development side: the same changed frames pass the gate, for the reader to record.
        self.prep(self.full["items_sha256"], "pillarbox", **named)
        self.assertEqual(c1.for_set(self.c1, self.set)["items_sha256"], self.full["items_sha256"])
        self.assertFalse(c1.development_side({"subjects": "subject-02"}))

    def test_a_set_that_is_not_caucafalls_needs_none(self):
        ur = self.d / "urfall"
        ur.mkdir()
        (ur / "index.jsonl").write_text(json.dumps({"sequence": "fall-01", "frame": 1, "label": -1}) + "\n")
        self.assertIsNone(c1.for_set(None, ur))

    def test_attrib_and_battery_refuse_without_it(self):
        import attrib
        import battery

        missing = str(self.d / "missing")
        out_json, out_md = self.d / "a.json", self.d / "a.md"
        self.refused(attrib.main, ["--infer", missing, "--set", str(self.set), "--fg", missing, "--out-json", str(out_json), "--out-md", str(out_md)])
        self.assertFalse(out_json.exists() or out_md.exists())
        out = self.d / "battery"
        self.refused(battery.main, ["--model", missing, "--dev", str(self.set), "--dev-fg", missing, "--sim", missing, "--out", str(out)])
        self.assertFalse(out.exists())
        # With the file, attrib passes the gate and stops only at its missing inputs.
        with self.assertRaises(FileNotFoundError):
            attrib.main(["--infer", missing, "--set", str(self.set), "--fg", missing, "--c1", str(self.c1), "--out-json", str(out_json), "--out-md", str(out_md)])

    def test_a_probe_carries_the_sets_c1_record(self):
        import probes

        out = self.d / "probe"
        self.assertEqual(probes.main(["photo", "--src", str(self.set), "--transforms", "blur:1.0", "--out", str(out)]), 0)
        self.assertEqual((out / "prepared.json").read_bytes(), (self.set / "prepared.json").read_bytes())
        self.assertEqual(c1.for_set(self.c1, out)["items_sha256"], self.full["items_sha256"])


if __name__ == "__main__":
    unittest.main()
