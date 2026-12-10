"""Self-tests of the integrity checks and the ratchet (run by `check.py --check`)."""
from __future__ import annotations

import gzip
import hashlib
import json
import sys
import tempfile
import unittest
from pathlib import Path

import code_checks
import data_checks
import docs_checks
import findings
import git_env
import ratchet
from findings import Finding


def write(root: Path, rel: str, text: str) -> Path:
    p = root / rel
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_text(text)
    return p


def write_gz(root: Path, rel: str, text: str) -> Path:
    """A deterministic gzip file (mtime 0), as vigil-wing writes the site's recordings."""
    p = root / rel
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_bytes(gzip.compress(text.encode(), mtime=0))
    return p


def sha(text: str) -> str:
    return hashlib.sha256(text.encode()).hexdigest()


class Load(unittest.TestCase):
    def test_plain_and_gzip_json_by_magic_bytes(self):
        with tempfile.TemporaryDirectory() as d:
            text = json.dumps({"breathing": [1, 2]})
            plain = write(Path(d), "a.json", text)
            packed = write_gz(Path(d), "a.json.gz", text)
            named_plain = write_gz(Path(d), "b.json", text)  # gzip, whatever its name says
            for p in (plain, packed, named_plain):
                self.assertEqual(findings.load_json(p), {"breathing": [1, 2]})
                self.assertEqual(findings.sha256_content(p), sha(text))
                self.assertEqual(findings.read_text(p), text)
            self.assertNotEqual(findings.sha256_file(packed), sha(text))


class Baselines(unittest.TestCase):
    def test_trivial_baseline_recovers_base_rate(self):
        # 100 frames, 40 positive; the model finds 36 of them with 24 false positives.
        tp, fp, p_, n = 36, 24, 40, 100
        tn = n - p_ - fp
        precision, recall, acc = tp / (tp + fp), tp / p_, (tp + tn) / n
        base, f1 = data_checks.trivial_floor_baseline(n, precision, recall, acc)
        self.assertAlmostEqual(base, 0.4, places=9)
        self.assertAlmostEqual(f1, 2 * 0.4 / 1.4, places=9)

    def test_audit_numbers(self):
        # The audit's UR Fall int8 row: base rate 0.431, trivial F1 0.602 (LEDGER E-04).
        base, f1 = data_checks.trivial_floor_baseline(2095, 0.44509596, 0.92469543, 0.47064438)
        self.assertAlmostEqual(base, 0.431, places=2)
        self.assertAlmostEqual(f1, 0.602, places=2)

    def test_ideal_breathing_in_an_apartment_recording(self):
        def samples(source, noise):
            return [{"t": 10.0 * i, "source": source, "rateBpm": 13.5 + noise * (i % 2), "truthBpm": 13.5}
                    for i in range(6)]

        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            rec = "web/public/recordings"
            write_gz(root, f"{rec}/wing_night_apt-2.json.gz",
                     json.dumps({"breathing": samples("ceiling-node-2", 0.0) + samples("robot-2", 0.4)}))
            # The perception copy and its timing match the same glob; neither is a recording.
            write_gz(root, f"{rec}/wing_night_apt-2_perception.json.gz",
                     json.dumps({"breathing": samples("ceiling-node-2", 0.0)}))
            write_gz(root, f"{rec}/wing_night_apt-2_perception_timing.json.gz",
                     json.dumps({"breathing": samples("ceiling-node-2", 0.0)}))
            got = [(f.id, f.key) for f in data_checks.check_baselines(root)]
            self.assertEqual(got, [("D-17", "recordings/wing_night_apt-2.json.gz:ceiling-node-2")])


class Provenance(unittest.TestCase):
    def test_manifest_coverage_and_fields(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            write(root, "code/in.txt", "input")
            write(root, "web/public/qnx/a.json", "{}")
            write(root, "web/public/qnx/b.json", "{}")
            write(root, "web/public/qnx/manifest.json", json.dumps({
                "generator": "tools/x.py", "commit": "abc", "inputs": {"code/in.txt": sha("input")},
                "outputs": {"a.json": sha("{}")}}))
            write(root, "web/public/favicon.svg", "<svg/>")
            keys = {(f.id, f.key) for f in data_checks.check_provenance(root)}
            self.assertEqual(keys, {("D-07", "qnx/b.json")})

    def test_bad_input_sha_and_missing_commit(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            write(root, "code/in.txt", "changed")
            write(root, "web/public/radar/r.json", "{}")
            write(root, "web/public/radar/manifest.json", json.dumps({
                "generator": "g", "sources": {"code/in.txt": sha("input")}, "outputs": {"r.json": sha("{}")}}))
            keys = {f.key for f in data_checks.check_provenance(root)}
            self.assertEqual(keys, {"radar/manifest.json:commit", "radar/manifest.json:code/in.txt"})

    def test_an_entry_input_pins_its_own_record_only(self):
        # A stream folder's record pins its recording's entry of recordings/manifest.json
        # (path#name, by that entry's own sha256), not the whole file (B-23).
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            rec = "web/public/recordings"
            entry = {"sha256": sha("apt-1"), "generator": "g", "command": "c", "commit": "abc",
                     "inputs": {}, "sourceSha256": sha("plain")}

            def recordings(files: dict) -> None:
                write(root, f"{rec}/manifest.json", json.dumps({"files": files}))

            write(root, "web/public/renders/stream/apt-1/stream.json", "{}")
            write(root, "web/public/renders/stream/apt-1/manifest.json", json.dumps({
                "generator": "vigil-optics", "commit": "abc", "renderCommit": "abc",
                "inputs": {f"{rec}/manifest.json#wing_night_apt-1.json.gz": sha("apt-1")},
                "outputs": {"stream.json": sha("{}")}}))

            def stream_findings() -> set:
                return {(f.key, f.message) for f in data_checks.check_provenance(root) if f.key.startswith("renders/stream/")}

            key = f"renders/stream/apt-1/manifest.json:{rec}/manifest.json#wing_night_apt-1.json.gz"
            recordings({"wing_night_apt-1.json.gz": entry})
            self.assertEqual(stream_findings(), set())
            # Another generator's record beside it (day.json's) leaves the stream record valid.
            recordings({"wing_night_apt-1.json.gz": entry, "day.json": {**entry, "sha256": sha("day")}})
            self.assertEqual(stream_findings(), set())
            # Its own entry changed, or gone, breaks it.
            recordings({"wing_night_apt-1.json.gz": {**entry, "sha256": sha("apt-1, re-reduced")}})
            self.assertEqual(stream_findings(), {(key, "input entry's sha256 does not match")})
            recordings({"day.json": entry})
            self.assertEqual(stream_findings(), {(key, "input entry does not exist (no files['wing_night_apt-1.json.gz'])")})
            # An entry of a file that is not there is a missing input, as for a whole file.
            (root / rec / "manifest.json").unlink()
            self.assertEqual(stream_findings(), {(key, "input does not exist")})

    def test_unknown_directory_is_new(self):
        self.assertEqual(data_checks.provenance_id("tenants/demo.json"), "NEW")
        self.assertEqual(data_checks.provenance_id("renders/stream/ir.mp4"), "B-23")
        self.assertEqual(data_checks.provenance_id("renders/ir_30.png"), "M-06")

    def test_pattern_ids_tell_perception_from_recording(self):
        pid = data_checks.provenance_id
        self.assertEqual(pid("recordings/wing_night_apt-3_perception.json.gz"), "E-18")
        self.assertEqual(pid("recordings/wing_night_apt-3_perception_timing.json.gz"), "E-18")
        self.assertEqual(pid("recordings/wing_night_apt-3.json.gz"), "B-23")
        self.assertEqual(pid("recordings/wing_night.json.gz"), "C-16")
        self.assertEqual(pid("recordings/manifest.json"), "C-16")
        self.assertEqual(pid("recordings/day.json"), "A-22")
        self.assertEqual(pid("recordings/night_bed_exit.json"), "NEW")  # retired: a leftover blocks

    def test_per_file_records(self):
        # vigil-wing's manifest: one record per file, sha256 over the JSON (inflated for .gz).
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            write(root, "perception/models/m.onnx", "model")
            apt3 = json.dumps({"breathing": []})
            write_gz(root, "web/public/recordings/wing_night_apt-3.json.gz", apt3)
            perc = write_gz(root, "web/public/recordings/wing_night_apt-3_perception.json.gz", "{}")
            write_gz(root, "web/public/recordings/wing_night_apt-4.json.gz", "{}")
            write_gz(root, "web/public/recordings/wing_night.json.gz", "{}")
            write(root, "web/public/recordings/day.json", "{}")

            def record(content_sha, inputs=None, drop=""):
                r = {"sha256": content_sha, "jsonBytes": 2, "bytes": 22, "generator": "vigil-wing 0.1.0",
                     "command": "vigil_wing_record", "commit": "abc",
                     "inputs": {"perception/models/m.onnx": sha("model")} if inputs is None else inputs}
                return {k: v for k, v in r.items() if k != drop}

            write(root, "web/public/recordings/manifest.json", json.dumps({"about": "x", "files": {
                "wing_night_apt-3.json.gz": record(sha(apt3)),
                # sha256 of the gzip bytes, not of the JSON in it
                "wing_night_apt-3_perception.json.gz": record(findings.sha256_file(perc)),
                "wing_night_apt-4.json.gz": record(sha("{}"), drop="command"),
                "wing_night_apt-5.json.gz": record(sha("{}")),
                "wing_night.json.gz": record(sha("{}"), {"perception/models/gone.onnx": sha("x"),
                                                         "/elsewhere/perception/models/m.onnx": sha("model")}),
            }}))
            got = {(f.id, f.key, f.message) for f in data_checks.check_provenance(root)}
            m = "recordings/manifest.json"
            self.assertEqual(got, {
                ("E-18", f"{m}:wing_night_apt-3_perception.json.gz", "sha256 of its JSON content does not match"),
                ("B-23", f"{m}:wing_night_apt-4.json.gz:command", "record has no 'command'"),
                ("B-23", f"{m}:wing_night_apt-5.json.gz", "listed file does not exist"),
                ("C-16", f"{m}:wing_night.json.gz:perception/models/gone.onnx", "input does not exist"),
                ("C-16", f"{m}:wing_night.json.gz:/elsewhere/perception/models/m.onnx",
                 "input is not a path inside the repository"),
                ("A-22", "recordings/day.json", "no manifest.json lists it (generator, commit, inputs)"),
            })

    def test_a_record_without_inputs_and_a_bad_files_object(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            write_gz(root, "web/public/recordings/wing_night_apt-1.json.gz", "{}")
            (root / "web/public/recordings/wing_night_apt-2.json.gz").write_bytes(b"\x1f\x8bnot deflate")
            full = {"sha256": sha("{}"), "generator": "g", "command": "c", "commit": "x"}
            write(root, "web/public/recordings/manifest.json", json.dumps({"files": {
                "wing_night_apt-1.json.gz": full, "wing_night_apt-2.json.gz": {**full, "inputs": {}}}}))
            write(root, "web/public/perception/manifest.json", json.dumps({"files": []}))
            got = {(f.id, f.key, f.message.split(" (")[0]) for f in data_checks.check_provenance(root)}
            self.assertEqual(got, {
                ("B-23", "recordings/manifest.json:wing_night_apt-1.json.gz:inputs", "record lists no inputs with their sha256"),
                ("B-23", "recordings/manifest.json:wing_night_apt-2.json.gz", "listed file does not inflate"),
                ("E-18", "perception/manifest.json:files", "'files' is not an object"),
            })

    def test_inputs_must_stay_inside_the_repository(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            self.assertEqual(data_checks.repo_path(root, "code/crates/w/../../../perception/m.onnx"),
                             root / "perception/m.onnx")
            for src in ("/abs/m.onnx", "../m.onnx", "code/../../m.onnx", ""):
                self.assertIsNone(data_checks.repo_path(root, src), src)


class Commits(unittest.TestCase):
    """A manifest's commit must be a commit of the repository that HEAD contains."""

    def setUp(self):
        git_env.own_repo(self)  # neither git() nor data_checks.py's on the repository inherits a GIT_DIR (#205)

    @staticmethod
    def git(root: Path, *args: str) -> str:
        import subprocess
        cmd = ["git", "-C", str(root), "-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false", *args]
        return subprocess.run(cmd, check=True, capture_output=True, text=True).stdout.strip()

    def repo(self, d: str) -> tuple[Path, str, str]:
        """A repository with a landed commit and one on a branch HEAD does not contain."""
        root = Path(d)
        self.git(root, "init", "-q", "-b", "main")
        write(root, "code/a.txt", "a")
        self.git(root, "add", ".")
        self.git(root, "commit", "-q", "-m", "landed")
        landed = self.git(root, "rev-parse", "HEAD")
        self.git(root, "checkout", "-q", "-b", "side")
        write(root, "code/b.txt", "b")
        self.git(root, "add", ".")
        self.git(root, "commit", "-q", "-m", "never landed")
        side = self.git(root, "rev-parse", "HEAD")
        self.git(root, "checkout", "-q", "main")
        return root, landed, side

    def test_only_commits_head_contains_pass(self):
        with tempfile.TemporaryDirectory() as d:
            root, landed, side = self.repo(d)
            write(root, "web/public/radar/manifest.json", json.dumps({"commit": landed}))
            write(root, "web/public/qnx/manifest.json", json.dumps({"commit": landed[:7]}))
            write(root, "web/public/renders/manifest.json", json.dumps({"commit": side}))
            write(root, "web/public/humans/manifest.json", json.dumps({"commit": "0123456789abcdef0123456789abcdef01234567"}))
            write(root, "web/public/tenants/manifest.json", json.dumps({"commit": landed[:7] + "+wip"}))
            write(root, "fixtures/manifest.json", json.dumps({"entries": {"f.json.gz": {"commit": side}}}))
            write(root, "docs/results/x/manifest.json", json.dumps({"files": {"a.json": {"commit": landed}}}))
            # A stream folder's render commit is checked as its record commit is.
            write(root, "web/public/renders/stream/a/manifest.json", json.dumps({"commit": landed, "renderCommit": side}))
            got = {(f.id, f.key) for f in data_checks.check_commits(root)}
            self.assertEqual(got, {
                ("NEW", "web/public/renders/stream/a/manifest.json:renderCommit"),
                ("NEW", "web/public/renders/manifest.json:commit"),
                ("NEW", "web/public/humans/manifest.json:commit"),
                ("M-17", "web/public/tenants/manifest.json:commit"),
                ("NEW", "fixtures/manifest.json:entries:f.json.gz:commit"),
            })
            why = {f.key: f.message for f in data_checks.check_commits(root)}
            self.assertIn("not an ancestor of HEAD", why["web/public/renders/manifest.json:commit"])
            self.assertIn("does not exist", why["web/public/humans/manifest.json:commit"])
            self.assertIn("not a commit id", why["web/public/tenants/manifest.json:commit"])

    def test_a_tree_without_git_cannot_pass(self):
        import os
        from unittest import mock
        with tempfile.TemporaryDirectory() as d, mock.patch.dict(os.environ, {"GIT_CEILING_DIRECTORIES": str(Path(d).parent)}):
            got = data_checks.check_commits(Path(d))
            self.assertEqual([(f.id, f.check) for f in got], [("NEW", "commits")])


class OneSite(unittest.TestCase):
    def test_disagreeing_nights_and_declared_nights(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            day = {"meta": {}, "wardName": "east wing", "residents": [
                {"info": {"id": "r1", "room": "apt-1/bedroom"}, "events": [{"t": 7300.0, "kind": "Fall"}]}]}
            wing = {"meta": {"startClockS": 7200.0, "durationS": 600.0}, "layout": {"name": "home, east wing"},
                    "residents": [{"id": "r1", "room": "apt-1/bedroom"}],
                    "events": [{"apartmentId": "apt-1", "event": {"t": 400.0, "kind": "Fall", "residentId": "r1"}}]}
            write(root, "web/public/recordings/day.json", json.dumps(day))
            write_gz(root, "web/public/recordings/wing_night.json.gz", json.dumps(wing))
            self.assertEqual([f.id for f in data_checks.check_one_site(root)], ["A-05"])
            # Apartment 1's recording names the room without its apartment.
            write_gz(root, "web/public/recordings/wing_night_apt-1.json.gz",
                     json.dumps({"residents": [{"id": "r1", "room": "bedroom"}]}))
            got = data_checks.check_one_site(root)
            self.assertEqual([f.id for f in got], ["A-26", "A-05"])
            self.assertEqual(got[0].message, "room ids differ: day.json 'apt-1/bedroom', "
                                             "wing_night.json.gz 'apt-1/bedroom', wing_night_apt-1.json.gz 'bedroom'")
            day["meta"]["nightId"], wing["meta"]["nightId"] = "n1", "n2"
            write(root, "web/public/recordings/day.json", json.dumps(day))
            write_gz(root, "web/public/recordings/wing_night.json.gz", json.dumps(wing))
            self.assertEqual([f.id for f in data_checks.check_one_site(root)], ["A-26"])


class Acceptance(unittest.TestCase):
    KEY = "recordings/wing_night.json.gz:acceptance"

    def test_no_acceptance_record_and_clamped_latency_in_the_gzip_wing(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            wing = {"meta": {}, "summaries": [{"apartmentId": "apt-1", "detection": [
                {"kind": "Fall", "trueT": 10.0, "detectedT": None},
                {"kind": "BedExit", "trueT": 20.0, "detectedT": 19.5, "timeToDetectS": 0.0}]}]}
            write_gz(root, "web/public/recordings/wing_night.json.gz", json.dumps(wing))
            got = data_checks.check_acceptance(root)
            self.assertEqual([(f.id, f.key) for f in got], [("C-24", "apt-1:BedExit:20.0"), ("C-08", self.KEY)])
            self.assertIn("no record of its story check", got[1].message)
            self.assertEqual(docs_checks.wing_score(root), (1, 2))

    def test_a_missed_reference_alert_is_a_score_not_a_finding(self):
        # vigil-wing story.rs `rule`: "Detection of the reference alerts is a score, not a condition."
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            wing = {"meta": {"acceptance": {"passed": True, "failures": []}}, "summaries": [{"apartmentId": "apt-4", "detection": [
                {"kind": "BedExit", "trueT": 110.5, "detectedT": 111.9, "timeToDetectS": 1.4},
                {"kind": "LongBathroomStay", "trueT": 733.9, "detectedT": None}]}]}
            write_gz(root, "web/public/recordings/wing_night.json.gz", json.dumps(wing))
            self.assertEqual(data_checks.check_acceptance(root), [])
            self.assertEqual(docs_checks.wing_score(root), (1, 2))

    def test_the_story_check_is_the_condition(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            failure = "apt-4 (Long bathroom stay; staff check): not back in bed at the end"
            cases = [
                ({"passed": True, "failures": []}, None),
                ({"passed": False, "failures": [failure]}, "failed its story check (1 failure(s): " + failure),
                ({"passed": False, "failures": []}, "says failed but names no failure"),
                ({"passed": True, "failures": [failure]}, "says passed but lists 1 failure(s)"),
                ({"failures": []}, "no record of its story check"),
            ]
            for acceptance, why in cases:
                wing = {"meta": {"acceptance": acceptance}, "summaries": []}
                write_gz(root, "web/public/recordings/wing_night.json.gz", json.dumps(wing))
                got = data_checks.check_acceptance(root)
                if why is None:
                    self.assertEqual(got, [], acceptance)
                else:
                    self.assertEqual([(f.id, f.key) for f in got], [("C-08", self.KEY)], acceptance)
                    self.assertIn(why, got[0].message)

    def test_an_event_no_device_can_detect_is_not_a_miss(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            wing = {"meta": {"acceptance": {"passed": True, "failures": []}}, "summaries": [{"apartmentId": "apt-6", "detection": [
                {"kind": "BedExit", "trueT": 10.0, "detectedT": 11.0, "timeToDetectS": 1.0},
                {"kind": "LeftApartment", "trueT": 20.0, "detectedT": None,
                 "notDetectable": "no installed room node sees the apartment's exit zone"}]}]}
            write_gz(root, "web/public/recordings/wing_night.json.gz", json.dumps(wing))
            self.assertEqual(data_checks.check_acceptance(root), [])
            self.assertEqual(docs_checks.wing_score(root), (1, 1))
            # Without its reason it is a miss again: in the score, still not a finding.
            del wing["summaries"][0]["detection"][1]["notDetectable"]
            write_gz(root, "web/public/recordings/wing_night.json.gz", json.dumps(wing))
            self.assertEqual(data_checks.check_acceptance(root), [])
            self.assertEqual(docs_checks.wing_score(root), (1, 2))


class Docs(unittest.TestCase):
    def test_a_code_blocks_command_inputs_are_checked_and_its_outputs_are_not(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            write(root, "fixtures/a.json.gz", "x")
            write(root, "code/crates/vigil-insights-lab/Cargo.toml", "[package]\n")
            write(root, "code/crates/vigil-insights-lab/src/bin/vigil_insights.rs", "")
            fence = "```"
            write(root, "docs/x.md", "\n".join([
                f"{fence}bash",
                "cd code",
                "cargo run -p vigil-insights-lab --bin vigil_insights -- episode \\",
                "  --recording ../fixtures/a.json.gz \\",
                "  --perception ../fixtures/missing.json.gz \\",
                "  --out target/insights/x.json",
                "vigil_wing_record --out-dir target/regen1/home --site-dir ../web/public/recordings > out/run.log",
                fence,
                "",
                # No cd: a cargo block runs in code/.
                fence,
                "cargo run -p vigil-insights-lab --bin vigil_insights -- x --recording=../fixtures/missing2.json.gz",
                # A path an earlier command of the block writes is no missing input.
                "cargo run -p vigil-insights-lab --bin vigil_insights -- fit --out ../fixtures/model.json",
                "cargo run -p vigil-insights-lab --bin vigil_insights -- nights --model ../fixtures/model.json",
                fence,
                "",
            ]))
            keys = sorted(f.key for f in docs_checks.check_doc_paths(root))
            # (a) an existing input after cd code: none; (b) a missing one: found; (c) outputs
            # (--out, --out-dir, --site-dir, > redirect): none; (d) cd code then ../: resolved.
            self.assertEqual(keys, ["docs/x.md:fixtures/missing.json.gz", "docs/x.md:fixtures/missing2.json.gz"])

    def test_candidate_path(self):
        self.assertEqual(docs_checks.candidate_path("code/crates/x/src/a.rs:12-20"), "code/crates/x/src/a.rs")
        # A doc citing a test fixture names a path the gate checks too.
        self.assertEqual(docs_checks.candidate_path("fixtures/recordings/hil/night_bed_exit.json.gz"),
                         "fixtures/recordings/hil/night_bed_exit.json.gz")
        self.assertEqual(docs_checks.candidate_path("crates/vigil-world"), "code/crates/vigil-world")
        self.assertIsNone(docs_checks.candidate_path("https://example.org/a"))
        self.assertIsNone(docs_checks.candidate_path("web/public/<id>.json"))
        self.assertIsNone(docs_checks.candidate_path("npm"))

    def test_score_quotes(self):
        got = docs_checks.score_quote_findings("19/21 events detected; 15 of 17 events detected", "m", (15, 17))
        self.assertEqual([f.key for f in got], ["m:19/21 events detected"])

    def test_site_map(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            write(root, "docs/SITE_MAP.md",
                  "# Site map\n\n## Routes\n\n| route | purpose | owner |\n|---|---|---|\n"
                  "| `/t/:tenant/s/:site` | **the care home** | P |\n"
                  "| `/twin?apt=N` | the Twin | C |\n| `/` (Day) | one day | D |\n"
                  "| `/wing`, `/ward` | redirect to the site | P |\n## Shared\n")
            write(root, "web/src/app/routes.tsx",
                  "const pages = [\n  {\n    index: true,\n    lazy: () => x,\n  },\n"
                  "  {\n    path: 'twin/:episodeId?',\n    lazy: () => y,\n  },\n"
                  "  {\n    path: 'wing',\n    lazy: () => import('@/pages/WingPage'),\n  },\n"
                  "  {\n    path: 'ward',\n    element: <Navigate to=\"/t/demo/s/x\" />,\n  },\n"
                  "  {\n    path: 'extra',\n    lazy: () => z,\n  },\n"
                  "  {\n    path: '*',\n    lazy: () => nf,\n  },\n];\n")
            got = [(f.id, f.key) for f in docs_checks.check_site_map(root)]
            self.assertEqual(got, [("SITE-01", "route:/extra"), ("DUP-01", "route:/wing")])
        self.assertEqual(docs_checks.route_key("/t/:tenant/s/:site"), "t/:*/s/:*")
        self.assertEqual(docs_checks.route_key("resident/:residentId?"), "resident/:*")
        self.assertEqual(docs_checks.route_key("/twin?apt=N"), "twin")

    def test_site_map_layout_route_does_not_take_the_index_key(self):
        # The app shell (`path: '/'` with children) comes after the pages in routes.tsx; the
        # index route that redirects must still be the one the "/" row is checked against.
        routes = ("const pages = [\n  {\n    index: true,\n    lazy: redirect('CareHome'),\n  },\n"
                  "  {\n    path: 'old',\n    lazy: () => import('@/pages/OldPage'),\n  },\n];\n"
                  "export const router = createHashRouter([\n  {\n    path: '/',\n"
                  "    element: <AppShell />,\n    children: pages,\n  },\n]);\n")
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            write(root, "docs/SITE_MAP.md",
                  "# Site map\n\n## Routes\n\n| route | purpose | owner |\n|---|---|---|\n"
                  "| `/` | redirect to the care home | D |\n| `/old` | redirect to the new page | D |\n")
            write(root, "web/src/app/routes.tsx", routes)
            got = [(f.id, f.key) for f in docs_checks.check_site_map(root)]
            # "/" redirects (no finding); "/old" still renders a page (DUP-01).
            self.assertEqual(got, [("DUP-01", "route:/old")])
        objects = docs_checks.route_objects(routes)
        self.assertEqual(sorted(objects), ["", "old"])
        self.assertIn("redirect(", objects[""][1])

    def test_readme_lists_gzip_recordings_and_families(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            write(root, "web/src/app/routes.tsx", "")
            write(root, "web/README.md",
                  "- `day.json` one day\n- `wing_night.json.gz` the home\n"
                  "- `recordings/wing_night_apt-<N>.json.gz` apartment N\n- `<name>.json` anything\n")
            rec = "web/public/recordings"
            for name in ("day.json", "wing_night.json.gz", "wing_night_apt-1.json.gz", "wing_night_apt-2.json.gz",
                         "wing_night_apt-1_perception.json.gz", "other.json", "manifest.json"):
                write(root, f"{rec}/{name}", "{}")
            keys = [f.key for f in docs_checks.check_readme(root)]
            self.assertEqual(keys, ["recording:other.json", "recording:wing_night_apt-1_perception.json.gz"])

    def test_false_phrase_inside_a_gzip_recording(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            write_gz(root, "web/public/recordings/wing_night_apt-1.json.gz",
                     json.dumps({"meta": {"physicsNotes": ["perception is not yet in the loop"]}}))
            got = [(f.id, f.key) for f in docs_checks.check_false_phrases(root)]
            self.assertEqual(got, [("D-01", "web/public/recordings/wing_night_apt-1.json.gz")])

    def test_real_phrases_in_recordings_are_allowed_only_in_the_pinned_file(self):
        stale = json.dumps({"meta": {"physicsNotes": ["ceiling unit: 30 mm lens aperture model"]}})
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            rec = "web/public/recordings/wing_night_apt-1.json.gz"
            write_gz(root, rec, stale)
            write(root, "code/crates/vigil-world/src/recorder.rs", '"(ceiling unit: 30 mm lens aperture model)"\n')
            sha = hashlib.sha256(stale.encode()).hexdigest()
            write(root, docs_checks.STALE_DATA, json.dumps(
                {"files": {rec: {"sha256": sha, "phrases": ["30 mm lens note"]}}}))
            got = [(f.id, f.key) for f in docs_checks.check_false_phrases(root)]
            # The source is never allowed; the pinned recording is.
            self.assertEqual(got, [("REAL-01", "code/crates/vigil-world/src/recorder.rs:30 mm lens note")])
            # Regenerated with the phrase still in it: another sha256, so it is a finding again.
            write_gz(root, rec, json.dumps({"meta": {"physicsNotes": ["30 mm lens aperture model", "run 2"]}}))
            got = [(f.id, f.key) for f in docs_checks.check_false_phrases(root)]
            self.assertIn(("REAL-01", f"{rec}:30 mm lens note"), got)

    def test_walker_delivery_in_a_doc_needs_the_descope_banner(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            write(root, "docs/A.md", "The robot brings the walking aid to the bed.\n")
            write(root, "docs/B.md", "> Walker delivery was descoped on 2026-11-15.\n\nThe robot tows the walker.\n")
            write(root, docs_checks.WALKER_RECORD, "The robot does not fetch or deliver walking aids.\n")
            write(root, "docs/C.md", "Aid out of reach: an alert to staff. The robot docks and maps.\n")
            pinned = "the hitch on the walking aid the robot tows\n"
            write(root, "docs/D.md", pinned)
            write(root, docs_checks.STALE_DATA, json.dumps({"files": {"docs/D.md": {
                "sha256": hashlib.sha256(pinned.encode()).hexdigest(), "phrases": ["walker delivery"]}}}))
            got = [f.key for f in docs_checks.check_false_phrases(root) if f.id == "REAL-01"]
            # A has no banner; B has one; the record is exempt; C is not delivery; D is pinned.
            self.assertEqual(got, ["docs/A.md:walker delivery"])
            write(root, "docs/D.md", pinned + "edited by its owner, the claim still in it\n")
            got = [f.key for f in docs_checks.check_false_phrases(root) if f.id == "REAL-01"]
            self.assertEqual(got, ["docs/A.md:walker delivery", "docs/D.md:walker delivery"])

    def test_readme_status_that_ran_on_qnx_names_qemu(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            write(root, "code/crates/vigil-a/Cargo.toml", "")
            write(root, "README.md", "# V\n\n## Status\n\n| area | status | crates |\n|---|---|---|\n"
                  "| A | built; ran on QNX 8.0 x86_64 in QEMU (emulated) | `vigil-a` |\n"
                  "| B | built; not yet run on QNX | `vigil-a` |\n"
                  "| C | built; ran on QNX (open loop) | `vigil-a` |\n"
                  "| D | built; tested on Linux; the link ran on QNX; the rest in QEMU | `vigil-a` |\n\n## Layout\n")
            got = [f.key for f in docs_checks.check_readme(root) if f.id == "REAL-01"]
            self.assertEqual(got, ["status:C", "status:D"])
        self.assertEqual(docs_checks.qnx_runs_without_qemu("Ran on QNX 8.0 (QEMU). Neither has run on QNX."), [])
        self.assertEqual(docs_checks.qnx_runs_without_qemu("The radar runs on QNX 8.0."), ["The radar runs on QNX 8.0."])

    def test_phrase_wraps_lines(self):
        self.assertTrue(docs_checks.phrase("all geometry and textures are procedural")
                        .search("All\ngeometry and textures are procedural."))


class Code(unittest.TestCase):
    def test_firewall_grep_ignores_comments(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            write(root, "code/crates/vigil-world/src/w.rs",
                  "// EventKind::RobotArrived is the robot's\nlet e = Event::new(EventKind::RobotBreathingCheck);\n")
            write(root, "code/crates/vigil-robot/src/m.rs", "EventKind::RobotArrived\n")
            got = [(f.id, f.key) for f in code_checks.check_firewall_grep(root)]
            self.assertEqual(got, [("B-07", "code/crates/vigil-world/src/w.rs:RobotBreathingCheck")])

    def test_recorded_only_variants_are_named_only_where_allowed(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            write(root, "README.md", "## Status\n\n| what | status | crates |\n|---|---|---|\n"
                  "| Robot | built | `vigil-robot`, `vigil-core`, `vigil-cloud` |\n| Sim | simulated | `vigil-wing` |\n")
            write(root, "code/crates/vigil-core/src/care.rs", "    /// Recorded only.\n    RobotBroughtAid,\n")
            write(root, "code/crates/vigil-cloud/src/views.rs", "robot(EventKind::RobotBroughtAid)\n")
            write(root, "code/crates/vigil-robot/src/mission.rs",
                  "// EventKind::RobotBroughtAid in a comment\nself.emit(EventKind::RobotBroughtAid, s, m);\n"
                  "let mode = RobotMode::FetchingAid;\nlet l = RobotLegKind::Push;\nlet f = RobotLegKind::Fall;\n")
            write(root, "code/crates/vigil-robot/tests/t.rs", "EventKind::RobotBroughtAid\n")
            # A simulated crate is checked too, by the qualified name (B45).
            write(root, "code/crates/vigil-wing/src/w.rs", "RobotLegKind::Fetch\n")
            got = [(f.id, f.key) for f in code_checks.check_recorded_only(root)]
            self.assertEqual(got, [("REC-01", "code/crates/vigil-robot/src/mission.rs:2:RobotBroughtAid"),
                                   ("REC-01", "code/crates/vigil-robot/src/mission.rs:3:FetchingAid"),
                                   ("REC-01", "code/crates/vigil-robot/src/mission.rs:4:RobotLegKind::Push"),
                                   ("REC-01", "code/crates/vigil-wing/src/w.rs:1:RobotLegKind::Fetch")])

    def test_recorded_only_in_simulator_code_by_qualified_name_arm_and_glob(self):
        # B45 (engineering review, 2026-11-20): the simulator crates too, by the qualified name; a file whose
        # only allowed use is a match arm fails on a planted producer; a glob import is a finding; the
        # simulated carer's own Phase::FetchingAid is not one; product code still by the bare name.
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            write(root, "README.md", "## Status\n\n| what | status | crates |\n|---|---|---|\n"
                  "| Core | built | `vigil-core`, `vigil-contract` |\n| Day | simulated | `vigil-day` |\n"
                  "| Wing | simulated; scripted | `vigil-wing` |\n")
            write(root, "code/crates/vigil-core/src/robot.rs", "    FetchingAid,\n    AtBedside,\n")
            write(root, "code/crates/vigil-contract/src/frame.rs", "    Hitch,\n")
            write(root, "code/crates/vigil-contract/src/x.rs", "let m = AidMover::Hitch;\n")
            write(root, "code/crates/vigil-day/src/assemble.rs",
                  "matches!(c.mode, RobotMode::FetchingAid | RobotMode::Responding)\n")
            write(root, "code/crates/vigil-day/src/robot.rs",
                  "RobotMode::FetchingAid => \"label\",\nRobotMode::AtBedside | RobotMode::Waiting => \"label\",\n"
                  "c.push(RobotMode::AtBedside, end, note);\nRobotMode::Waiting => RobotMode::FetchingAid,\n")
            write(root, "code/crates/vigil-wing/src/errands.rs", "// RobotLegKind::Fetch in a comment\n")
            write(root, "code/crates/vigil-wing/src/motion.rs",
                  "use vigil_core::robot::RobotMode::*;\nSome(AidMover::Hitch) => v_hitch(),\n")
            write(root, "code/crates/vigil-wing/src/sim.rs", "use vigil_contract::AidMover::*;\nlet m = Hitch;\n")
            write(root, "code/crates/vigil-wing/src/staff.rs", "Phase::FetchingAid { call, stage } => self.fetch(),\n")
            write(root, "code/crates/vigil-wing/src/story.rs", "let e = EventKind::RobotBroughtAid;\n")
            got = [(f.id, f.key) for f in code_checks.check_recorded_only(root)]
            self.assertEqual(got, [("REC-01", "code/crates/vigil-contract/src/x.rs:1:Hitch"),
                                   ("REC-01", "code/crates/vigil-day/src/robot.rs:3:RobotMode::AtBedside"),
                                   ("REC-01", "code/crates/vigil-day/src/robot.rs:4:RobotMode::FetchingAid"),
                                   ("REC-01", "code/crates/vigil-wing/src/sim.rs:1:AidMover::*"),
                                   ("REC-01", "code/crates/vigil-wing/src/story.rs:1:EventKind::RobotBroughtAid")])

    def test_sim_provisioning_finds_planted_producers_and_spares_the_named_replays(self):
        """T-PROV (N-32): a planted commissioning literal, a RobotConfig and a Configure, and care
        plans from the layout's exit zones in a src/ and a tests/ file of bus clients are found by
        line; the five scoring-only replays and the two definitions they call are not, nor a type
        position, a comment, or a product crate; an apartment rasteriser that marks cells itself is."""
        delegating = ("pub fn rasterise(layout: &Layout) -> Grid {\n"
                      "    use vigil_mapping::floor_plan::{rasterise_in, FLOOR_PLAN_PAD_M};\n"
                      "    rasterise_in(layout, [0.0, 0.0], [1.0, 1.0], 0.04)\n"
                      "}\n")
        replays = {
            "code/crates/vigil-wing/src/exit_strips.rs":
                "pub fn plan_of(rec: &Recording) -> Result<Plan, String> {\n"
                "    let care = vigil_world::demo_home::care_plan(&r.id, false, &apt)?;\n}\n"
                "pub fn self_check() -> Result<(), String> {\n"
                "    let care = vigil_world::demo_home::care_plan(\"resident-1\", false, &apt)?;\n}\n",
            "code/crates/vigil-wing/src/scoring.rs":
                "    fn a_door_alert_is_scored_by_the_exit_it_happened_at() {\n"
                "        let z = vigil_world::world::exit_zone_polygons(&apt);\n    }\n",
            "code/crates/vigil-wing/src/resident.rs":
                "    fn every_residents_door_alerts_are_those_of_the_zone_before_the_reveal() {\n"
                "        let r = |zones: &[Vec<[f32; 2]>]| Reference::new(&plan.care_plan(zones.to_vec()));\n    }\n",
            "code/crates/vigil-wing/src/staff.rs":
                "    fn demo_policy() -> vigil_care::DispatchPolicy {\n"
                "        let zones = vigil_world::world::exit_zone_polygons(&vigil_world::apartment::build());\n    }\n",
            "code/crates/vigil-world/src/world.rs":
                "pub fn exit_zone_polygons(apt: &Apartment) -> Vec<Vec<[f32; 2]>> {\n    exit_zones(apt)\n}\n"
                "pub fn commissioned(&self) -> &CommissionedMsg {\n    &self.commissioned\n}\n"
                "impl Shown for vigil_nodes::msg::ConfirmedMapMsg {\n}\n",
            "code/crates/vigil-world/src/demo_home.rs":
                "pub fn care_plan(resident_id: &str, uses_walking_aid: bool, apt: &Apartment) -> Result<CarePlanMsg, String> {\n"
                "    CarePlanMsg::commissioned(t, d, uses_walking_aid, crate::world::exit_zone_polygons(apt))\n}\n",
        }
        self.assertEqual(len(code_checks.SIM_PROVISIONING_REPLAYS), 5, "the five named replays")
        named = {f for _, f in code_checks.SIM_PROVISIONING_REPLAYS}
        self.assertEqual(named, {"plan_of", "self_check", "a_door_alert_is_scored_by_the_exit_it_happened_at",
                                 "every_residents_door_alerts_are_those_of_the_zone_before_the_reveal", "demo_policy"})
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            for path, text in replays.items():
                write(root, path, text)
            write(root, "code/crates/vigil-world/src/apartment.rs", delegating)
            # The one constructor's own crate is a product crate: never scanned.
            write(root, "code/crates/vigil-nodes/src/commissioned.rs", "let msg = CommissionedMsg { map: confirmed(reply) };\n")
            self.assertEqual(code_checks.check_sim_provisioning(root), [], "the replays, definitions and type positions")
            write(root, "code/crates/vigil-wing/src/w.rs",
                  "// let m = CommissionedMsg { map: Err(e) };\n"
                  "let m = vigil_nodes::msg::CommissionedMsg { map: Err(e) };\n"
                  "let r = RobotMapMsg {\n")
            write(root, "code/crates/vigil-hil/src/resim.rs",
                  "/// RobotConfig is gone (RobotReq::Configure too).\n"
                  "let c = RobotConfig { map, robot_radius_m, places, room_view };\n"
                  "bus.robot(RobotReq::Configure(c));\n"
                  "let ok = RobotRep::Configured;\n")
            write(root, "code/crates/vigil-mapping-lab/src/bin/traverse.rs",
                  "fn run(slot: usize) -> Result<(), String> {\n"
                  "    // let z = exit_zone_polygons(&apt);\n"
                  "    let z = vigil_world::world::exit_zone_polygons(&apt);\n}\n")
            write(root, "code/crates/vigil-world/tests/camera.rs",
                  "fn configure(bus: &mut dyn ProductBus) {\n"
                  "    let plan = vigil_world::demo_home::care_plan(\"resident-1\", true, &apt).unwrap();\n}\n")
            write(root, "code/crates/vigil-world/src/apartment.rs",
                  "pub fn rasterise(layout: &Layout) -> Grid {\n"
                  "    let mut g = Grid::new([0.0, 0.0], [1.0, 1.0], 0.04);\n"
                  "    g.fill_segment(a, b, 0.12);\n    g\n}\n")
            got = [(f.id, f.key) for f in code_checks.check_sim_provisioning(root)]
            self.assertEqual(got, [
                ("N-32", "code/crates/vigil-world/tests/camera.rs:2:demo_home::care_plan"),
                ("N-32", "code/crates/vigil-wing/src/w.rs:2:CommissionedMsg literal"),
                ("N-32", "code/crates/vigil-wing/src/w.rs:3:RobotMapMsg literal"),
                ("N-32", "code/crates/vigil-hil/src/resim.rs:2:RobotConfig"),
                ("N-32", "code/crates/vigil-hil/src/resim.rs:3:RobotReq::Configure"),
                ("N-32", "code/crates/vigil-mapping-lab/src/bin/traverse.rs:3:exit_zone_polygons"),
                ("N-32", "code/crates/vigil-world/src/apartment.rs:rasterise"),
            ])
            by_key = {f.key: f.message for f in code_checks.check_sim_provisioning(root)}
            replay_msg = by_key["code/crates/vigil-mapping-lab/src/bin/traverse.rs:3:exit_zone_polygons"]
            for f in named:
                self.assertIn(f, replay_msg, "the message names the five replays")
            self.assertIn("fill_segment", by_key["code/crates/vigil-world/src/apartment.rs:rasterise"])
            self.assertIn("Grid::new", by_key["code/crates/vigil-world/src/apartment.rs:rasterise"])

    def test_reachability_and_templates(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            write(root, "web/src/main.tsx", "import { a } from '@/lib/a';\nimport './style.css';\n")
            write(root, "web/src/lib/a.ts", "export const a = `recordings/${id}_perception.json`; // renders.json\n")
            write(root, "web/src/style.css", "")
            write(root, "web/src/lib/dead.ts", "export const d = 1;\n")
            write(root, "web/src/lib/a.test.ts", "")
            # The tests' shared helpers are not app modules.
            write(root, "web/src/test/fixtures.ts", "export const f = 1;\n")
            write(root, "web/public/recordings/night_perception.json", "{}")
            write(root, "web/public/renders/renders.json", "{}")
            self.assertEqual([f.key for f in code_checks.check_modules(root)], ["web/src/lib/dead.ts"])
            self.assertEqual([f.key for f in code_checks.check_public_files(root)], ["renders/renders.json"])

    def test_a_module_a_tool_imports_is_reachable(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            write(root, "web/src/main.tsx", "export {};\n")
            write(root, "web/src/scene/check.ts", "export const c = 1;\n")
            write(root, "web/src/scene/inPage.ts", "export const p = 1;\n")
            write(root, "web/tools/check.mjs", "import { c } from '../src/scene/check.ts';\n"
                                               "await page.evaluate(() => import('/src/scene/inPage.ts'));\n")
            self.assertEqual(code_checks.check_modules(root), [])

    def test_a_gzip_data_file_names_the_files_it_references(self):
        # The page fetches the wing; the wing names each apartment's recording.
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            write(root, "web/src/main.tsx", "export const w = 'recordings/wing_night.json.gz';\n")
            write_gz(root, "web/public/recordings/wing_night.json.gz",
                     json.dumps({"apartments": [{"recording": "recordings/wing_night_apt-1.json.gz"}]}))
            write_gz(root, "web/public/recordings/wing_night_apt-1.json.gz", "{}")
            write_gz(root, "web/public/recordings/wing_night_apt-2.json.gz", "{}")
            self.assertEqual([f.key for f in code_checks.check_public_files(root)],
                             ["recordings/wing_night_apt-2.json.gz"])

    def test_loose_templates_match_nothing(self):
        self.assertEqual(code_checks.template_patterns("`${a}/${b}`"), [])


class BomIndex(unittest.TestCase):
    def test_verified_rows_cite_indexed_datasheets(self):
        import bom_checks
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            write(root, "hardware/robot/BOM.md",
                  "| subsystem | status | datasheets |\n|---|---|---|\n"
                  "| LiDAR | verified | slamtec-c1 |\n"
                  "| Radar | prototype verified | acc-a121, gone |\n"
                  "| Motors | part pending | – |\n"
                  "| Camera | verified | – |\n")
            write(root, "hardware/DATASHEETS.md",
                  "# Datasheet index\n\n## Slamtec C1 (slamtec-c1)\n\n- sha256: `ab`\n\n"
                  "| quantity | value | where |\n|---|---|---|\n| rate | 10 Hz | p.3 |\n\n"
                  "## A121 (acc-a121)\n\n- url: https://example.org/a121\n\n| quantity | value | where |\n|---|---|---|\n")
            keys = [f.key for f in bom_checks.check_bom_index(root)]
            self.assertEqual(keys, ["Radar:acc-a121", "Radar:gone", "Camera"])


class Wrap(unittest.TestCase):
    def test_a_failing_sync_check_becomes_findings_per_path(self):
        import check
        with tempfile.TemporaryDirectory() as d:
            out = Path(d) / "r.json"
            script = write(Path(d), "fake_sync.py", "import sys\nprint('ok      web/public/radar/a.json')\n"
                                                    "print('DIFFERS web/public/qnx/manifest.json')\n"
                                                    "print('DIFFERS web/public/radar/manifest.json')\nsys.exit(1)\n")
            check.main(["wrap", "--name", "evidence-sync", "--id", "D-07", "--id-map",
                        "web/public/radar=D-19", "--out", str(out), "--", sys.executable, str(script)])
            got = json.loads(out.read_text())
            self.assertEqual(got["ran"], ["evidence-sync"])
            self.assertEqual([(f["id"], f["key"]) for f in got["findings"]],
                             [("D-07", "web/public/qnx/manifest.json"), ("D-19", "web/public/radar/manifest.json")])
            ok = write(Path(d), "ok.py", "print('check: OK')\n")
            check.main(["wrap", "--name", "humans-sync", "--id", "M-11", "--out", str(out), "--", sys.executable, str(ok)])
            self.assertEqual(json.loads(out.read_text())["findings"], [])

    def test_a_label_names_the_command_whatever_its_last_words(self):
        # tools/gate.sh runs HEAD's copy of a sync tool on a patched tree (--check --root TREE); the
        # finding's message names the tool as its own path does, so it is the same line either way.
        import check
        with tempfile.TemporaryDirectory() as d:
            out = Path(d) / "r.json"
            script = write(Path(d), "fake_sync.py", "import sys\nprint('DIFFERS web/public/devices/manifest.json')\n"
                                                    "print('check: FAIL')\nsys.exit(1)\n")
            check.main(["wrap", "--name", "devices-sync", "--id", "D-21", "--label", "tools/devices/sync_web.py --check",
                        "--out", str(out), "--", sys.executable, str(script), "--check", "--root", d])
            self.assertEqual([f["message"] for f in json.loads(out.read_text())["findings"]],
                             ["tools/devices/sync_web.py --check failed: check: FAIL"])
            check.main(["wrap", "--name", "devices-sync", "--id", "D-21", "--out", str(out), "--",
                        sys.executable, str(script), "--check", "--root", d])
            self.assertEqual([f["message"] for f in json.loads(out.read_text())["findings"]],
                             [f"--root {d} failed: check: FAIL"])


class DepFirewall(unittest.TestCase):
    def test_normal_deps_to_the_simulator_are_found_dev_deps_are_not(self):
        def pkg(n):
            return {"id": f"{n} 0.1", "name": n}

        def dep(n, kind=None):
            return {"pkg": f"{n} 0.1", "dep_kinds": [{"kind": kind}]}

        meta = {"packages": [pkg(n) for n in ("vigil-care", "vigil-perception", "vigil-core", "vigil-world",
                                               "vigil-optics", "vigil-perception-lab")],
                "resolve": {"nodes": [
                    {"id": "vigil-care 0.1", "deps": [dep("vigil-core")]},
                    {"id": "vigil-core 0.1", "deps": [dep("vigil-world")]},
                    {"id": "vigil-perception 0.1", "deps": [dep("vigil-optics", "dev"), dep("vigil-core")]},
                    {"id": "vigil-world 0.1", "deps": []}]}}
        simulator = {"vigil-world", "vigil-optics", "vigil-perception-lab"}
        got = code_checks.dep_firewall(meta, ["vigil-care", "vigil-core", "vigil-perception"], simulator)
        self.assertEqual(sorted((p, s) for p, s, _ in got),
                         [("vigil-care", "vigil-world"), ("vigil-core", "vigil-world"),
                          ("vigil-perception", "vigil-world")])
        self.assertEqual([path for p, _, path in got if p == "vigil-care"][0],
                         ["vigil-care", "vigil-core", "vigil-world"])

    def test_the_readme_status_table_says_what_ships(self):
        readme = ("# Vigil\n\n## Status\n\n| area | status | crates |\n|---|---|---|\n"
                  "| Radar | built; ran on QNX | `vigil-radar`, `vigil-dsp` |\n"
                  "| Optics | simulated; people are meshes | `vigil-optics` |\n"
                  "| Benches | tools | `vigil-hil`, `vigil-bench` |\n"
                  "| Robot cameras | simulated sensors; the product logic is built | `vigil-optics`, `vigil-robot` |\n"
                  "| Robot | built; open loop | `vigil-robot` |\n"
                  "| Hardware | designed, from one source | `vigil-hw` |\n"
                  "| Cloud | planned | none yet |\n\n## Layout\n\n| path | what |\n|---|---|\n"
                  "| `code/` | `vigil-world` |\n")
        products, simulator = code_checks.crate_roles(readme)
        self.assertEqual(products, ["vigil-dsp", "vigil-radar", "vigil-robot"])
        self.assertEqual(simulator, {"vigil-optics", "vigil-hil", "vigil-bench"})
        self.assertEqual(code_checks.crate_roles("# no status table\n"), ([], set()))


class FeatureFirewall(unittest.TestCase):
    def test_every_member_but_the_simulator_and_its_tools_is_checked_with_or_without_a_binary(self):
        import feature_firewall

        def pkg(n, *kinds):
            return {"id": f"{n} 0.1.0", "name": n, "targets": [{"kind": [k]} for k in kinds]}

        meta = {"packages": [pkg("vigil-nodes", "lib", "bin"), pkg("vigil-care", "lib"), pkg("vigil-wing", "lib", "bin"),
                             pkg("vigil-cloud", "bin"), pkg("vigil-new", "lib"), pkg("serde", "lib")],
                "workspace_members": ["vigil-nodes 0.1.0", "vigil-care 0.1.0", "vigil-wing 0.1.0", "vigil-cloud 0.1.0",
                                      "vigil-new 0.1.0"]}
        # A library-only product crate and a crate nobody has classified are checked; the
        # simulator is not, and neither is a dependency outside the workspace.
        self.assertEqual(feature_firewall.product_packages(meta), ["vigil-care", "vigil-cloud", "vigil-new", "vigil-nodes"])

    def test_no_crate_readme_calls_built_is_left_unchecked(self):
        import feature_firewall
        readme = (Path(__file__).resolve().parents[2] / "README.md").read_text()
        products, simulator = code_checks.crate_roles(readme)
        self.assertEqual(sorted(set(products) & set(feature_firewall.NOT_SHIPPED)), [])
        self.assertEqual(sorted(set(feature_firewall.NOT_SHIPPED) - simulator), [],
                         "every crate the firewall leaves out is a simulated or tools crate in README.md")

    def test_a_shipping_script_without_the_firewall_is_a_finding(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            for script in code_checks.SHIPPING_BUILDS:
                write(root, script, "python3 tools/provenance/feature_firewall.py -p vigil-nodes\ncargo build\n")
            self.assertEqual(code_checks.unchecked_shipping_builds(root), [])
            write(root, "tools/deploy_web.sh", "cargo build -p vigil-cloud\n")
            got = [(f.id, f.key) for f in code_checks.unchecked_shipping_builds(root)]
            self.assertEqual(got, [("DEP-02", "tools/deploy_web.sh")])

    def test_this_trees_shipping_scripts_check_the_firewall(self):
        self.assertEqual(code_checks.unchecked_shipping_builds(Path(__file__).resolve().parents[2]), [])


class Clones(unittest.TestCase):
    def test_one_finding_per_file_pair(self):
        import check
        with tempfile.TemporaryDirectory() as d:
            report = write(Path(d), "jscpd-report.json", json.dumps({"duplicates": [
                {"lines": 9, "firstFile": {"name": "b.rs", "start": 1}, "secondFile": {"name": "a.rs", "start": 4}},
                {"lines": 3, "firstFile": {"name": "a.rs", "start": 9}, "secondFile": {"name": "b.rs", "start": 20}},
                {"lines": 5, "firstFile": {"name": "x.ts", "start": 2}, "secondFile": {"name": "x.ts", "start": 40}}]}))
            out = Path(d) / "r.json"
            check.main(["jscpd", "--report", str(report), "--out", str(out)])
            got = json.loads(out.read_text())
            self.assertEqual([(f["id"], f["key"]) for f in got["findings"]],
                             [("DUP-02", "a.rs ~ b.rs"), ("DUP-02", "x.ts ~ x.ts")])
            self.assertIn("2 clone(s), 12 lines", got["findings"][0]["message"])


class Ratchet(unittest.TestCase):
    def test_merge_ids_changes_only_the_named_entries(self):
        doc = {"ledger": "L", "open": {
            "A-22": {"owner": "DAY", "checks": ["provenance"], "allow": ["a"], "why": "hand-written"},
            "DUP-02": {"owner": "X", "checks": ["clones"], "allow": ["old ~ pair"], "why": "w"},
            "M-07": {"owner": "INTEGRITY", "checks": ["modules"], "allow": ["m"], "why": "w"}}}
        found = [Finding("DUP-01", "site-map", "route:/wing", "x"), Finding("DUP-02", "clones", "a ~ b", "x"),
                 Finding("M-11", "provenance", "humans/new.glb", "x")]
        merged = ratchet.merge_ids(doc, ratchet.suggest(found, {"DUP-01": "CAREHOME"}), ["DUP-01", "DUP-02"])
        self.assertEqual(list(merged["open"]), ["A-22", "DUP-01", "DUP-02", "M-07"])
        self.assertEqual(merged["open"]["A-22"], doc["open"]["A-22"])
        self.assertEqual(merged["open"]["DUP-01"]["owner"], "CAREHOME")
        self.assertEqual(merged["open"]["DUP-02"]["allow"], ["a ~ b"])
        self.assertNotIn("M-11", merged["open"])  # another id's new instance is not made known
        self.assertEqual(merged["ledger"], "L")
        gone = ratchet.merge_ids(doc, ratchet.suggest([]), ["DUP-02"])
        self.assertNotIn("DUP-02", gone["open"])

    def test_known_blocking_closable(self):
        f1 = Finding("A-22", "provenance", "recordings/day.json", "x")
        f2 = Finding("A-22", "provenance", "recordings/other.json", "x")
        f3 = Finding("NEW", "modules", "web/src/x.ts", "x")
        open_ = {"A-22": {"owner": "DAY", "why": "w", "checks": ["provenance"], "allow": ["recordings/day.json"]},
                 "M-07": {"owner": "INTEGRITY", "why": "w", "checks": ["modules"]}}
        v = ratchet.judge([f1, f2, f3], open_, {"provenance", "modules"}, [])
        self.assertEqual(v.known, [f1])
        self.assertEqual([f.key for f, _ in v.blocking], ["recordings/other.json", "web/src/x.ts"])
        self.assertEqual(v.closable, ["M-07"])
        self.assertFalse(v.ok)

    def test_resolved_instances_never_block_and_prune_drops_them(self):
        still = Finding("D-17", "baselines", "night:ceiling", "x")
        open_ = {"D-17": {"owner": "VITALS", "why": "w", "checks": ["baselines"],
                          "allow": ["night:ceiling", "wing:ceiling-node-2"]},
                 "E-04": {"owner": "PERCEPTION-V2", "why": "w", "checks": ["baselines"], "allow": ["fp32"]},
                 "C-08": {"owner": "CAREHOME", "why": "w", "checks": ["acceptance"], "allow": ["wing"]}}
        v = ratchet.judge([still], open_, {"baselines"}, [])
        self.assertTrue(v.ok)
        self.assertEqual(v.closable, ["E-04"])
        self.assertEqual(v.stale_keys, [("D-17", "wing:ceiling-node-2"), ("E-04", "fp32")])
        doc, removed = ratchet.prune({"ledger": "L", "open": open_}, v)
        self.assertEqual(sorted(doc["open"]), ["C-08", "D-17"])  # C-08's check did not run: kept
        self.assertEqual(doc["open"]["D-17"]["allow"], ["night:ceiling"])
        self.assertEqual(removed, 2)
        self.assertEqual(open_["D-17"]["allow"], ["night:ceiling", "wing:ceiling-node-2"])  # input untouched

    def test_check_not_run_is_not_closable(self):
        open_ = {"C-08": {"owner": "CAREHOME", "why": "w", "checks": ["acceptance"]}}
        v = ratchet.judge([], open_, {"provenance"}, [])
        self.assertEqual(v.closable, [])
        self.assertTrue(v.ok)

    def test_routing_owners_and_ranges(self):
        with tempfile.TemporaryDirectory() as d:
            p = write(Path(d), "R.md", "| owner | what | findings |\n|---|---|---|\n"
                                       "| DAY | day | A-01, A-25 (caption) |\n"
                                       "| PERCEPTION-V2 | x | E-01 (retrain), E-03 to E-05, B-11 |\n")
            owners = ratchet.routing_owners(p)
            self.assertEqual(owners["A-25"], "DAY")
            self.assertEqual([owners[i] for i in ("E-03", "E-04", "E-05", "B-11")], ["PERCEPTION-V2"] * 4)
            self.assertNotIn("E-06", owners)

    def test_ledger_ids(self):
        with tempfile.TemporaryDirectory() as d:
            p = write(Path(d), "L.md", "| A-01 | x |\n| B-12 (also C-1) | y |\nnot | C-03 |\n")
            self.assertEqual(ratchet.ledger_ids(p), {"A-01", "B-12"})


# The firewall-test step's cargo log (tools/gate.sh runs `cargo test --release --workspace -q --
# --ignored audit_`), in libtest's terse form as this toolchain prints it, and verbose.
D29 = "radar::tests::audit_d_29_the_ceiling_configuration_runs_on_the_a121"
TERSE_D29 = f"""running 1 test
{D29} --- FAILED
failures:

---- {D29} stdout ----
thread '{D29}' (4174298) panicked at crates/vigil-core/src/radar.rs:374:9:
sweep 1333.5 µs in a 1000.0 µs period, frame 17.04 ms in 50.00 ms

failures:
    {D29}

test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 13 filtered out; finished in 0.00s
"""
VERBOSE_D29 = TERSE_D29.replace(f"{D29} --- FAILED", f"test {D29} ... FAILED")
D29_OPEN = {"D-29": {"owner": "VITALS-C", "why": "w", "checks": ["firewall-test"], "allow": [D29]}}


class CargoAudit(unittest.TestCase):
    def test_a_failing_audit_test_is_one_instance_of_its_id_in_either_format(self):
        import check
        for log in (TERSE_D29, VERBOSE_D29):
            got = [(f.id, f.check, f.key) for f in check.cargo_findings(log)]
            # The failures list and the stdout header name it again, and are not instances.
            self.assertEqual(got, [("D-29", "firewall-test", D29)])
        self.assertTrue(ratchet.judge(check.cargo_findings(TERSE_D29), D29_OPEN, {"firewall-test"}, []).ok)

    def test_a_failing_test_without_audit_is_new(self):
        import check
        for log in (TERSE_D29.replace(D29, "radar::tests::other"), TERSE_D29 + "\nradar::tests::other --- FAILED\n"):
            got = [(f.id, f.key) for f in check.cargo_findings(log)]
            self.assertIn(("NEW", "build"), got, log)
            self.assertFalse(ratchet.judge(check.cargo_findings(log), D29_OPEN, {"firewall-test"}, []).ok)

    def test_an_audit_id_not_open_blocks(self):
        import check
        log = TERSE_D29.replace("audit_d_29", "audit_d_30")
        v = ratchet.judge(check.cargo_findings(log), D29_OPEN, {"firewall-test"}, [])
        self.assertEqual([(f.id, why) for f, why in v.blocking], [("D-30", "D-30 is not open")])

    def test_d_29_passing_is_resolved_and_pruned(self):
        import check
        passing = "running 1 test\n.\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 13 filtered out\n"
        self.assertEqual(check.cargo_findings(passing), [])
        v = ratchet.judge([], D29_OPEN, {"firewall-test"}, [])
        self.assertTrue(v.ok)
        self.assertEqual(v.closable, ["D-29"])
        self.assertEqual(ratchet.prune({"ledger": "L", "open": D29_OPEN}, v)[0]["open"], {})

    def test_audit_tests_of_one_id_are_known_one_by_one_by_their_allow_entries(self):
        """D-30 has two audit tests, each its own instance with its own allow entry: both failing
        are known; a third test of that id that fails without an allow entry blocks."""
        import check
        names = [f"place_bounds::tests::audit_d_30_{n}" for n in ("at_rest", "where_the_care_rule_decides", "unlisted")]

        def log(failing):
            return (f"running {len(failing)} tests\n" + "".join(f"{n} --- FAILED\n" for n in failing)
                    + f"\ntest result: FAILED. 0 passed; {len(failing)} failed; 0 ignored\n")

        d30_open = {"D-30": {"owner": "ROBOT-SENSORS", "why": "w", "checks": ["firewall-test"], "allow": names[:2]}}
        two = ratchet.judge(check.cargo_findings(log(names[:2])), d30_open, {"firewall-test"}, [])
        self.assertTrue(two.ok)
        self.assertEqual(sorted((f.id, f.key) for f in two.known), [("D-30", n) for n in sorted(names[:2])])
        self.assertEqual(two.blocking, [])
        three = ratchet.judge(check.cargo_findings(log(names)), d30_open, {"firewall-test"}, [])
        self.assertFalse(three.ok)
        self.assertEqual(len(three.known), 2)
        self.assertEqual([(f.id, f.key, why) for f, why in three.blocking],
                         [("D-30", names[2], "D-30 is open, but this instance is new")])


if __name__ == "__main__":
    unittest.main()
