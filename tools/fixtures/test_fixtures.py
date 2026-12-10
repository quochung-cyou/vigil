"""Tests for tools/fixtures/fixtures.py: the manifest check, and `add`'s refusal of a file whose
run manifest the contract's reader does not read (vigil_manifest_check, built here once) or
whose run is a draft or a commissioning run. Its port of vigil-contract's `publish_refusal` is
checked against the contract's own examples,
web/src/data/contract/generated/commissioningRefusalCases.json: vigil-contract site_files.rs
`commissioning_refusal_cases` with the verdict Rust gives each, written by the contract's tests
and kept fresh by tools/contract/ts_sync.py --check. The wing's layout record takes no run
manifest (the per-path rule, `path_refusal`): it is added without one, and checked as the
recordings are.

    python3 tools/fixtures/fixtures.py --self-test
"""
from __future__ import annotations

import gzip
import hashlib
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))

import fixtures  # noqa: E402

CASES = fixtures.ROOT / "web/src/data/contract/generated/commissioningRefusalCases.json"
FILE = f"{fixtures.RECORDINGS}/a.json.gz"
JSON = b'{"a":1}'
LAYOUT = fixtures.LAYOUT_RECORD
LAYOUT_JSON = b'{"layout":{}}\n'
# As vigil-wing writes it: the f32 position through serde_json's Value.
PLACE = {"apartmentId": "apt-1", "place": "the walker's parking place",
         "at": [2.950000047683716, 1.149999976158142], "reason": "place moved: no row"}
REFUSAL = ("commissioning run: uncalibrated aid places the walker's parking place at (2.950, 1.150) m "
           "in apt-1 (place moved: no row); not publishable")


def entry(json_bytes: bytes = JSON, **fields) -> dict:
    """A run folder's manifest entry for a file holding `json_bytes` (vigil-contract SiteFileEntry)."""
    return {"sha256": hashlib.sha256(json_bytes).hexdigest(), "jsonBytes": len(json_bytes),
            "generator": "vigil-wing 0.1.0", "command": "vigil_wing_record", "commit": "c", "inputs": {}, **fields}


def commissioning(e: dict) -> dict:
    return {**e, fixtures.UNCALIBRATED: [PLACE]}


def draft(e: dict) -> dict:
    """A draft run's entry: `"draft": true` and no commit key (vigil-contract SiteFileEntry)."""
    return {**{k: v for k, v in e.items() if k != "commit"}, fixtures.DRAFT: True}


def cli(*args: str) -> subprocess.CompletedProcess:
    """fixtures.py on the command line, on this checkout: only for calls it refuses before
    reading or writing anything."""
    return subprocess.run([sys.executable, str(Path(fixtures.__file__)), *args], capture_output=True, text=True)


class Repo(unittest.TestCase):
    """A temporary repository holding FILE (the gzip of JSON) and a run folder for its manifest."""

    def setUp(self):
        d = tempfile.TemporaryDirectory()
        self.addCleanup(d.cleanup)
        self.root = Path(d.name)
        (self.root / fixtures.RECORDINGS).mkdir(parents=True)
        (self.root / FILE).write_bytes(gzip.compress(JSON, mtime=0))
        self.run_dir = self.root / "code/target/run"
        self.run_dir.mkdir(parents=True)

    def run_manifest(self, files: dict) -> Path:
        path = self.run_dir / "manifest.json"
        path.write_text(json.dumps({"about": "the run folder", "files": files}))
        return path

    def add(self, run_manifest: Path | None, rel: str = FILE) -> dict:
        return fixtures.add(self.root, rel, "gen", "cmd", "abc", "note", run_manifest=run_manifest)

    def refusal(self, run_manifest: Path | None, rel: str = FILE) -> str:
        """`add`'s message; it leaves the fixtures manifest as it was."""
        path = self.root / fixtures.MANIFEST
        before = path.read_bytes() if path.exists() else None
        with self.assertRaises(SystemExit) as cm:
            self.add(run_manifest, rel)
        self.assertEqual(path.read_bytes() if path.exists() else None, before, "a refused add changed the manifest")
        return str(cm.exception.code)


class Check(Repo):
    def test_the_manifest_holds_and_catches_a_changed_or_missing_file(self):
        f = self.root / FILE
        self.assertEqual(fixtures.check(self.root), [f"{FILE}: no entry in {fixtures.MANIFEST}"])
        e = self.add(self.run_manifest({"a.json": entry()}))
        self.assertEqual(e["jsonSha256"], hashlib.sha256(JSON).hexdigest())
        self.assertEqual(fixtures.check(self.root), [])
        f.write_bytes(gzip.compress(b'{"a":2}', mtime=0))
        self.assertTrue(any("jsonSha256" in p for p in fixtures.check(self.root)), fixtures.check(self.root))
        f.unlink()
        self.assertEqual(fixtures.check(self.root), [f"{FILE}: in {fixtures.MANIFEST} but missing"])

    def test_the_root_flag_checks_that_tree_only(self):
        # The gate runs HEAD's copy of this tool on a patched tree (tools/gate.sh fixtures-check,
        # --check --root TREE): the files and the manifest read are that tree's, never this tool's own.
        fixtures.save(self.root, {"entries": {FILE: fixtures.describe(self.root, FILE)}})
        run = lambda: subprocess.run([sys.executable, str(Path(fixtures.__file__)), "--check", "--root", str(self.root)],
                                     capture_output=True, text=True)
        ok = run()
        self.assertEqual((ok.returncode, ok.stdout.strip()), (0, "fixtures: OK"), ok.stderr)
        (self.root / FILE).write_bytes(gzip.compress(b'{"a":2}', mtime=0))
        bad = run()
        self.assertEqual(bad.returncode, 1, bad.stdout + bad.stderr)
        self.assertIn(f"fixtures: {FILE}: jsonSha256 is ", bad.stderr)


class Refusal(Repo):
    def test_a_normal_runs_file_is_added(self):
        self.add(self.run_manifest({"a.json": entry(), "a_log.json": entry(b"{}")}))
        got = fixtures.load(self.root)["entries"][FILE]
        self.assertEqual((got["generator"], got["command"], got["commit"], got["note"]), ("gen", "cmd", "abc", "note"))

    def test_a_commissioning_runs_file_is_refused_naming_its_places(self):
        m = self.run_manifest({"a.json": commissioning(entry())})
        self.assertEqual(self.refusal(m), f"{FILE}: not added: {m} a.json: {REFUSAL}")

    def test_any_other_entry_of_the_run_that_is_a_commissioning_runs_refuses_it_too(self):
        m = self.run_manifest({"a.json": entry(), "a_log.json": commissioning(entry(b"{}"))})
        self.assertEqual(self.refusal(m), f"{FILE}: not added: {m} a_log.json: {REFUSAL}")

    def test_a_manifest_without_an_entry_for_the_file_is_refused(self):
        m = self.run_manifest({"b.json": entry(b'{"b":1}')})
        self.assertIn(f"no entry holds {FILE}'s JSON (sha256 {hashlib.sha256(JSON).hexdigest()})", self.refusal(m))


class Draft(Repo):
    """A draft run (vigil_wing_record --draft) publishes nothing: the port of `publish_refusal`
    refuses its entry before any commissioning places, and the run's manifest refuses the file
    whichever entry is the draft's. `"draft": false` is a stamped run's entry."""

    def test_a_draft_entry_is_refused_before_its_places(self):
        self.assertEqual(fixtures.entry_refusal(draft(entry())), fixtures.DRAFT_REFUSAL)
        self.assertEqual(fixtures.entry_refusal(commissioning(draft(entry()))), fixtures.DRAFT_REFUSAL)
        self.assertEqual(fixtures.entry_refusal(commissioning(entry())), REFUSAL)
        self.assertIsNone(fixtures.entry_refusal({**entry(), fixtures.DRAFT: False}))

    def test_a_draft_runs_manifest_refuses_the_file(self):
        sha = hashlib.sha256(JSON).hexdigest()
        m = self.run_manifest({"a.json": draft(entry())})
        self.assertEqual(fixtures.run_refusal(m, FILE, sha), f"{m} a.json: {fixtures.DRAFT_REFUSAL}")
        m = self.run_manifest({"a.json": entry(), "a_log.json": draft(entry(b"{}"))})
        self.assertEqual(fixtures.run_refusal(m, FILE, sha), f"{m} a_log.json: {fixtures.DRAFT_REFUSAL}")


class TheContractsReader(Repo):
    """A run manifest the contract's reader does not read is refused first, with its message."""

    def test_a_manifest_missing_a_required_field_is_refused_with_the_readers_message(self):
        e = entry()
        del e["inputs"]
        m = self.run_manifest({"a.json": e})
        self.assertEqual(self.refusal(m), f"{FILE}: not added: {m}: files.a.json: missing field `inputs`")

    def test_a_valid_clean_manifest_reads(self):
        m = self.run_manifest({"a.json": entry(), "a_log.json": entry(b"{}")})
        self.assertIsNone(fixtures.manifest_refusal(m, fixtures.manifest_checker()))

    def test_without_a_run_manifest_it_is_refused(self):
        m = self.run_dir / "manifest.json"
        self.assertTrue(self.refusal(m).startswith(f"{FILE}: not added: {m}: No such file"), self.refusal(m))

    def test_a_manifest_that_is_not_a_run_folders_is_refused(self):
        m = self.run_dir / "manifest.json"
        m.write_text(json.dumps({"entries": {FILE: entry()}}))  # the fixtures' own manifest's shape
        self.assertEqual(self.refusal(m), f"{FILE}: not added: {m}: no files object")

    def test_an_entry_no_reader_takes_is_refused(self):
        m = self.run_manifest({"a.json": entry(**{fixtures.UNCALIBRATED: None})})
        self.assertTrue(self.refusal(m).startswith(f"{FILE}: not added: {m}: files.a.json: invalid type: null"),
                        self.refusal(m))
        m = self.run_manifest({"a.json": entry(**{fixtures.UNCALIBRATED: [{**PLACE, "at": [1.0]}]})})
        self.assertTrue(self.refusal(m).startswith(f"{FILE}: not added: {m}: files.a.json: invalid length 1"),
                        self.refusal(m))

    def test_the_command_line_needs_the_run_manifest(self):
        cmd = [sys.executable, str(Path(fixtures.__file__)), "add", FILE,
               "--generator", "g", "--command", "c", "--commit", "x", "--note", "n"]
        p = subprocess.run(cmd, capture_output=True, text=True)
        self.assertEqual(p.returncode, 2, p.stderr)
        self.assertIn("--run-manifest", p.stderr)
        # The per-path rule's message, on the command line and from `add`.
        need = f"{FILE}: not added: a recording needs its run folder's manifest (--run-manifest <run folder>/manifest.json)"
        self.assertIn(need, p.stderr)
        self.assertEqual(self.refusal(None), need)


class AgreesWithTheContract(Repo):
    """fixtures.py's rule gives every example of vigil-contract's the verdict Rust gives it, and
    the contract's reader (vigil_manifest_check) reads exactly the examples marked readable."""

    def cases(self) -> list:
        return json.loads(CASES.read_text())

    def test_every_readable_example_gets_the_contracts_verdict(self):
        for c in self.cases():
            with self.subTest(c["name"]):
                if c["readable"]:
                    self.assertEqual(fixtures.entry_refusal(c["entry"]), c["refusal"])
                else:
                    self.assertIsNone(c["refusal"])

    def test_add_refuses_exactly_the_examples_the_contract_refuses(self):
        sha = hashlib.sha256(JSON).hexdigest()
        for c in self.cases():
            with self.subTest(c["name"]):
                m = self.run_manifest({"a.json": {**c["entry"], "sha256": sha}})
                if c["readable"] and c["refusal"] is None:
                    self.add(m)
                elif c["readable"]:
                    self.assertEqual(self.refusal(m), f"{FILE}: not added: {m} a.json: {c['refusal']}")
                else:
                    self.assertTrue(self.refusal(m).startswith(f"{FILE}: not added: {m}: files.a.json: "))

    def test_the_examples_cover_the_rule(self):
        cases = self.cases()
        readable = [c for c in cases if c["readable"]]
        places = [c["entry"].get(fixtures.UNCALIBRATED) for c in readable]
        self.assertIn(None, places, "an entry without the field (a normal run's, the older format)")
        self.assertIn([], places, "an empty list")
        self.assertTrue(any(c["refusal"] and len(p) == 1 for c, p in zip(readable, places)), "one place")
        self.assertTrue(any(c["refusal"] and len(p) == 2 for c, p in zip(readable, places)), "two places")
        self.assertTrue(any(not c["readable"] for c in cases), "an entry no reader takes")
        # The draft refusal's text is the contract's (site_files.rs DRAFT_REFUSAL), exported here:
        # fixtures.py's copy is held to it.
        self.assertTrue(any(c["entry"].get(fixtures.DRAFT) is True and c["refusal"] == fixtures.DRAFT_REFUSAL
                            for c in readable), "a draft run's entry, refused with the contract's text")


class WingRepo(Repo):
    """The temporary repository with the wing's layout record too (plain JSON, its own folder)."""

    def setUp(self):
        super().setUp()
        (self.root / fixtures.WING).mkdir(parents=True)
        (self.root / LAYOUT).write_bytes(LAYOUT_JSON)


class Wing(WingRepo):
    """The layout record is checked as the recordings are (HEAD's self-test, B31a)."""

    def test_the_layout_record_is_unrecorded_at_first_and_then_recorded(self):
        self.assertIn(f"{LAYOUT}: no entry in {fixtures.MANIFEST}", fixtures.check(self.root))
        self.add(None, LAYOUT)
        self.assertIn(LAYOUT, fixtures.load(self.root)["entries"])
        self.assertNotIn(f"{LAYOUT}: no entry in {fixtures.MANIFEST}", fixtures.check(self.root))

    def test_its_sha256_is_its_json_sha256_plain_json(self):
        e = self.add(None, LAYOUT)
        self.assertEqual((e["sha256"], e["jsonSha256"]), (hashlib.sha256(LAYOUT_JSON).hexdigest(),) * 2)

    def test_no_wing_problem_after_the_add(self):
        self.add(None, LAYOUT)
        problems = fixtures.check(self.root)
        self.assertFalse([p for p in problems if p.startswith(fixtures.WING)], problems)

    def test_a_file_outside_the_fixture_folders_is_refused(self):
        self.assertEqual(self.refusal(None, "fixtures/other/x.json"),
                         "fixtures/other/x.json: fixtures live under fixtures/recordings/ or fixtures/wing/")


class PerPathRule(WingRepo):
    """Each file keeps one provenance check: a recording its run manifest (TheContractsReader,
    Refusal), the layout record vigil-wing tests/layout_fixture.rs, so it takes no run manifest."""

    def test_the_layout_record_adds_without_a_run_manifest(self):
        unread = AssertionError("the layout record's add built or ran the manifest reader")
        with mock.patch.object(fixtures, "manifest_checker", side_effect=unread), \
                mock.patch.object(fixtures, "manifest_refusal", side_effect=unread):
            e = self.add(None, LAYOUT)
        self.assertEqual(fixtures.load(self.root)["entries"], {LAYOUT: e})
        self.assertEqual((e["generator"], e["command"], e["commit"], e["note"]), ("gen", "cmd", "abc", "note"))

    def test_a_run_manifest_for_the_layout_record_is_refused(self):
        m = self.run_manifest({"layout.json": entry(LAYOUT_JSON)})
        refused = (f"{LAYOUT}: not added: the layout record is checked by vigil-wing tests/layout_fixture.rs, "
                   "not a run manifest")
        self.assertEqual(self.refusal(m, LAYOUT), refused)
        # On the command line a usage error, before anything is built, read or written.
        p = cli("add", LAYOUT, "--run-manifest", str(m), "--generator", "g", "--command", "c", "--commit", "x",
                "--note", "n")
        self.assertEqual(p.returncode, 2, p.stderr)
        self.assertIn(refused, p.stderr)

    def test_the_device_map_replies_add_without_a_run_manifest_and_refuse_one(self):
        replies = fixtures.DEVICE_MAP_REPLIES
        (self.root / replies).write_bytes(b'{"apt-1": {}}\n')
        unread = AssertionError("the device map replies' add built or ran the manifest reader")
        with mock.patch.object(fixtures, "manifest_checker", side_effect=unread), \
                mock.patch.object(fixtures, "manifest_refusal", side_effect=unread):
            e = self.add(None, replies)
        self.assertEqual(fixtures.load(self.root)["entries"][replies], e)
        m = self.run_manifest({"device_map_replies.json": entry(b'{"apt-1": {}}\n')})
        self.assertEqual(self.refusal(m, replies),
                         f"{replies}: not added: the device map replies are checked by vigil-cloud tests/cloud.rs (T-REPLY), "
                         "not a run manifest")

    def test_another_path_under_the_wing_folder_is_refused(self):
        other = f"{fixtures.WING}/other.json"
        (self.root / other).write_bytes(LAYOUT_JSON)
        refused = (f"{other}: not added: the files under fixtures/wing/ are the layout record, fixtures/wing/layout.json, "
                   "and the device map replies, fixtures/wing/device_map_replies.json")
        self.assertEqual(self.refusal(None, other), refused)
        self.assertEqual(self.refusal(self.run_manifest({"other.json": entry(LAYOUT_JSON)}), other), refused)
        p = cli("add", other, "--generator", "g", "--command", "c", "--commit", "x", "--note", "n")
        self.assertEqual(p.returncode, 2, p.stderr)
        self.assertIn(refused, p.stderr)


if __name__ == "__main__":
    unittest.main()
