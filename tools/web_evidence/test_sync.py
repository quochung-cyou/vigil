"""Tests for tools/web_evidence/sync.py: the parsers on small sources, the whole
build on a synthetic repository (with a stand-in for the radar tool, so no cargo
build), and --check on the real one (which builds and runs the radar tool).

    python3 -m unittest discover -s tools/web_evidence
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

sys.path.insert(0, str(Path(__file__).resolve().parent))

import sync  # noqa: E402

sys.path.append(str(Path(__file__).resolve().parents[1] / "provenance"))  # git_env: a test repository's git (#205)
import git_env  # noqa: E402

MSG_RS = """\
pub struct Other {
    pub x: f32,
}

#[derive(Clone)]
pub enum CeilingReq {
    /// (Re)start the pipeline.
    Configure(RadarConfig),
    /// One radar frame.
    Radar(RadarFrame),
    /// One camera frame.
    Camera { t: f32, pixels: Vec<u8> },
}

pub enum CareReq {
    Configure,
    Observe(ObservationMsg),
}

pub enum RobotReq {
    Tick(ViewMsg),
}
"""

NAMES_RS = 'pub const CEILING: &str = "vigil-ceiling-1";\npub const CARE: &str = "vigil-care";\n' \
           'pub const ROBOT: &str = "vigil-robot";\npub const GATEWAY_PORT: u16 = 7701;\n'

RADAR_RS = """\
pub const CARRIER_HZ: f64 = 60.5e9;
pub const POINT_SPACING_M: f64 = 2.5e-3;
impl Profile {
    pub fn radial_resolution_fwhm_m(self) -> f64 {
        match self {
            Profile::P1 => 0.030,
            Profile::P3 => 0.089,
        }
    }
}
impl RadarConfig {
    pub fn breathing_default(start_m: f64, end_m: f64) -> Self {
        let step_length = 24u16;
        RadarConfig {
            profile: Profile::P3,
            hwaas: 32,
            start_point,
            num_points,
            step_length,
            sweeps_per_frame: 16,
            sweep_rate_hz: 1000.0,
            frame_rate_hz: 20.0,
        }
    }
}
"""

TOOL_SRC = "//! The ceiling radar's configuration as the product uses it, for the website.\n"


def tool_json(commit: str = "3c3a0fd", **changes) -> dict:
    """What vigil_radar_config_json --check prints (shortened), with its run record."""
    doc = {
        "antenna": {"label": "20 mm lens", "lensDiameterM": 0.02, "hpbwDeg": 14.47},
        "carrierHz": 60.5e9,
        "config": {"profile": "P3", "hwaas": 32, "startPoint": 120, "numPoints": 39, "stepLength": 24,
                   "sweepsPerFrame": 16, "sweepRateHz": 1000.0, "frameRateHz": 20.0},
        "device": "ceiling-node-1",
        "generator": "vigil-vitals-lab vigil_radar_config_json",
        "lens": {"apertureEfficiency": 0.5, "diameterM": 0.02, "hpbwDeg": 14.47},
        "pointSpacingM": 0.0025,
        "provenance": {"command": "vigil_radar_config_json --check", "commit": commit, "dirty": True,
                       "generator": "vigil-vitals-lab vigil_radar_config_json", "inputs": []},
        "radialResolutionFwhmM": 0.089,
        "rangeM": [0.3, 2.58],
        "snrCurve": {"what": "chest SNR", "points": [{"distanceM": 0.3, "snrDb": 45.5}]},
        "speedOfLightMS": 299792458.0,
        "wavelengthM": 299792458.0 / 60.5e9,
    }
    doc.update(changes)
    return doc


def fake_tool(**changes):
    """A radar tool for sync.run that prints tool_json(**changes) instead of building with cargo."""
    return lambda root: json.dumps(tool_json(**changes), indent=2).encode()
HIL_SH = 'echo "VIGIL-HOGS-BEGIN"; hogs -i 1 -s 5 2>&1; echo "VIGIL-HOGS-END"\n'

CONSOLE = """\
ceiling-node: serving vigil-ceiling-1
care-node: serving vigil-care
gateway: listening on 0.0.0.0:7701
VIGIL-PIDIN-BEGIN
  339983 ./ceiling-node                                   1 Nov 11 22:52  10r \n\
  348176 ./care-node                                      1 Nov 11 22:52  10r \n\
  393236 ./gateway                                        1 Nov 11 22:53  10r \n\
VIGIL-PIDIN-END
VIGIL-READY QNX vigil-qnx 8.0.0 x86pc x86_64
\x1b[?7hVIGIL-HOGS-BEGIN
      PID           NAME  MSEC PIDS  SYS       MEMORY
   348176    ./care-node     1   0%   0%   2156k   0%
   393236      ./gateway  1335   0%  26%   2732k   0%
   339983  ./ceiling-nod  1977   1%  39%   2760k   0%
   163853        io-sock 129523  96% 2590%  25620k   1%
        0         [idle]  2538   1%  50%      0k   0%
        1         [idle]  2834   2%  56%      0k   0%
VIGIL-HOGS-END
VIGIL-MEM-BEGIN
     pid tid name                         prio STATE                      code  data        stack
  339983   1 ./ceiling-node                10r RUNNING                     24M 2248K    512K/512K
             ceiling-node                  @5c57a78000                  22M  764K
             **zero ELF**                  @17b186d000 (       0)            4096
             **heap**                      @33a80da000 (       0)           1368K
  393236   1 ./gateway                     10r REPLY                       18M 2748K    512K/512K
             **heap**                      @582f6ca000 (       0)           1048K
             **heap**                      @582f90f000 (       0)             64K
VIGIL-MEM-END
"""

BINS = {
    "ceiling-node": "//! Room node process: the radar pipeline behind `vigil-ceiling-1`.\n",
    "care-node": "//! Care process: vigil-care rules behind `vigil-care`.\n",
    "gateway": "//! Gateway process: TCP from the host to the node processes.\n",
    "robot-node": "//! Robot process: the mission behind `vigil-robot`.\n",
}


def qnx_run() -> dict:
    case = {"case": {}, "frames": 2, "ipc_ns": [150_000, 2_000_000], "node_ns": [65_000, 66_000],
            "total_ns": [1, 1]}
    return {
        "bus": "tcp:127.0.0.1:7701",
        "os": "qnx x86_64",
        "radar": [case, case],
        "resim": {"care_ipc_ns": [148_354, 200_000], "care_node_ns": [3_385, 4_000],
                  "robot_ipc_ns": [1, 2, 3, 4], "robot_node_ns": [5, 6, 7, 8],
                  "events": [dict(EVENT)]},
    }


EVENT = {"t": 0.1, "kind": "StateChanged", "severity": "Info", "source": "ceiling-node-1",
         "message": "LyingInBed"}


def linux_run() -> dict:
    return {"bus": "local", "os": "linux (in-process)", "resim": {"events": [dict(EVENT)]}}


def make_repo(root: Path) -> None:
    def put(rel: str, data: str | bytes) -> None:
        path = root / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data.encode() if isinstance(data, str) else data)

    recording = json.dumps({"meta": {"durationS": 0.2, "frameRateHz": 10.0}}).encode()
    put(str(sync.RECORDING), gzip.compress(recording, mtime=0))
    sha = hashlib.sha256(recording).hexdigest()
    q = "docs/results/qnx/"
    put(q + "summary.json", '{"closedLoop": null}\n')
    put(q + "compare.json", "{}\n")
    put(q + "bench.json", "{}\n")
    put(q + "inputs.sha256", f"{sha}  recording.json\n")
    put(q + "closed_loop_linux_ipc_report.json", '{"match": {"pass": true}}\n')
    put(q + "console.txt", CONSOLE)
    put(q + "qnx_run.json", json.dumps(qnx_run()))
    put(q + "linux_run.json", json.dumps(linux_run()))
    put("code/crates/vigil-nodes/src/msg.rs", MSG_RS)
    put("code/crates/vigil-nodes/src/names.rs", NAMES_RS)
    for name, src in BINS.items():
        put(f"code/crates/vigil-nodes/src/bin/{name}.rs", src)
    put("code/crates/vigil-core/src/radar.rs", RADAR_RS)
    put(str(sync.RADAR_TOOL_SRC), TOOL_SRC)
    put("code/tools/qnx/hil.sh", HIL_SH)


class Parsers(unittest.TestCase):
    def test_enums_keep_order_and_docs(self):
        enums = sync.parse_enums(MSG_RS)
        self.assertEqual(sorted(enums), ["CareReq", "CeilingReq", "RobotReq"])
        self.assertEqual([v["name"] for v in enums["CeilingReq"]], ["Configure", "Radar", "Camera"])
        self.assertEqual(enums["CeilingReq"][1]["doc"], "One radar frame.")
        self.assertEqual(enums["CareReq"][0], {"name": "Configure", "doc": ""})

    def test_unclosed_enum_is_an_error(self):
        with self.assertRaises(sync.SourceError):
            sync.parse_enums("pub enum A {\n    B,\n")

    def test_names(self):
        self.assertEqual(sync.parse_names(NAMES_RS),
                         {"CEILING": "vigil-ceiling-1", "CARE": "vigil-care", "ROBOT": "vigil-robot"})

    def test_sizes_in_kib(self):
        self.assertEqual(sync.size_k("24M"), 24 * 1024)
        self.assertEqual(sync.size_k("2248K"), 2248)
        self.assertEqual(sync.size_k("2760k"), 2760)
        self.assertEqual(sync.size_k("4096"), 4)
        with self.assertRaises(sync.SourceError):
            sync.size_k("N/A")

    def test_console(self):
        c = sync.parse_console(CONSOLE)
        self.assertEqual(c["os"], "QNX vigil-qnx 8.0.0 x86pc x86_64")
        self.assertEqual(c["serving"], {"ceiling-node": "vigil-ceiling-1", "care-node": "vigil-care"})
        self.assertEqual(c["listening"], {"gateway": "0.0.0.0:7701"})
        self.assertEqual([p["binary"] for p in c["processes"]], ["ceiling-node", "care-node", "gateway"])
        self.assertEqual(c["vcpus"], 2)
        # Only our processes, found by pid (hogs truncates the name); io-sock is not ours.
        self.assertEqual(c["hogs"][0][339983], {"msec": 1977, "sysPct": 39, "memoryK": 2760.0})
        self.assertNotIn(163853, c["hogs"][0])
        # io-sock at 2590 % SYS: this block counts since boot, so it is no CPU measurement.
        self.assertEqual(c["hogs_valid"], [False])
        windowed = CONSOLE.replace("129523  96% 2590%", "  4823  96%   96%")
        self.assertEqual(sync.parse_console(windowed)["hogs_valid"], [True])
        mem = c["mem"][0]
        self.assertEqual(mem[339983]["state"], "RUNNING")
        self.assertEqual(mem[339983]["codeK"], 24 * 1024)
        self.assertEqual(mem[339983]["heapK"], 1368)
        self.assertEqual(mem[393236]["heapK"], 1048 + 64)

    def test_console_reads_the_start_up_lines_as_the_processes_print_them_now(self):
        # care-node reports its boot counter first, the gateway its link after the address
        # (vigil-nodes bin/care-node.rs and bin/gateway.rs, as on the 87cd024 run's console).
        now = CONSOLE.replace(
            "care-node: serving vigil-care",
            "care-node: boot 1 (nonce 100957d2acc4907f; counter in /data/vigil), serving vigil-care",
        ).replace("gateway: listening on 0.0.0.0:7701", "gateway: listening on 0.0.0.0:7711 (Noise IK, 1 allowed host key(s))")
        c = sync.parse_console(now)
        self.assertEqual(c["serving"], {"ceiling-node": "vigil-ceiling-1", "care-node": "vigil-care"})
        self.assertEqual(c["listening"], {"gateway": "0.0.0.0:7711"})
        # Not a start-up line: a name in the middle of other text is not a registration.
        other = CONSOLE.replace("care-node: serving vigil-care", "care-node: serving vigil-care twice")
        self.assertEqual(sync.parse_console(other)["serving"], {"ceiling-node": "vigil-ceiling-1"})

    def test_unbalanced_blocks_are_errors(self):
        with self.assertRaises(sync.SourceError):
            sync.blocks("VIGIL-MEM-BEGIN\nx\n", "MEM")
        with self.assertRaises(sync.SourceError):
            sync.blocks("x\nVIGIL-MEM-END\n", "MEM")

    def test_radar_is_the_tools_json_without_its_run_record(self):
        r = sync.radar_from_tool(fake_tool()(None))
        self.assertNotIn("provenance", r)
        expected = tool_json()
        del expected["provenance"]
        self.assertEqual(r, expected)
        # Key order is the tool's, so the published bytes follow the tool's output.
        self.assertEqual(list(r), [k for k in tool_json() if k != "provenance"])

    def test_radar_without_what_the_website_reads_is_an_error(self):
        lens = {"apertureEfficiency": 0.5, "hpbwDeg": 14.47}
        config = {**tool_json()["config"]}
        del config["frameRateHz"]
        for bad, says in ((tool_json(lens=lens), "lens.diameterM"), (tool_json(config=config), "config.frameRateHz"),
                          (tool_json(device=None), "no device"), (tool_json(lens=[1]), "'lens' is not an object")):
            with self.assertRaisesRegex(sync.SourceError, says):
                sync.radar_from_tool(json.dumps(bad).encode())
        with self.assertRaisesRegex(sync.SourceError, "did not print JSON"):
            sync.radar_from_tool(b"thread 'main' panicked")
        with self.assertRaisesRegex(sync.SourceError, "not an object"):
            sync.radar_from_tool(b"[1, 2]")

    def test_a_radar_tool_that_fails_is_an_error(self):
        with tempfile.TemporaryDirectory() as d:
            (Path(d) / "code").mkdir()
            with self.assertRaisesRegex(sync.SourceError, "could not run|failed"):
                sync.run_radar_tool(Path(d), cargo=str(Path(d) / "no-such-cargo"))

    def test_calls_rates_and_units(self):
        radar = sync.radar_from_tool(fake_tool()(None))
        calls = sync.derive_calls(qnx_run(), {"durationS": 0.2}, radar, sync.parse_enums(MSG_RS))
        ceiling, care, robot = calls["links"]
        self.assertEqual(ceiling["count"], 4)
        self.assertEqual(ceiling["ratePerS"], 20.0)
        self.assertEqual(ceiling["roundTripUs"], [150.0, 2000.0, 150.0, 2000.0])
        self.assertEqual(care["request"], "CareReq::Observe")
        self.assertEqual(care["roundTripUs"], [148.4, 200.0])
        self.assertAlmostEqual(care["ratePerS"], 10.0)
        self.assertAlmostEqual(robot["ratePerS"], 20.0)
        self.assertIsNone(calls["timestamps"])

    def test_calls_need_the_request_in_the_protocol(self):
        radar = sync.radar_from_tool(fake_tool()(None))
        enums = sync.parse_enums(MSG_RS.replace("    Observe(ObservationMsg),\n", ""))
        with self.assertRaises(sync.SourceError):
            sync.derive_calls(qnx_run(), {"durationS": 0.2}, radar, enums)

    def test_events_are_one_lane_per_os_in_order(self):
        events = sync.derive_events(qnx_run(), linux_run(), {"durationS": 0.2})
        self.assertEqual(events["qnx"], {"os": "qnx x86_64", "events": [EVENT]})
        self.assertEqual(events["linux"]["os"], "linux (in-process)")
        self.assertEqual(events["linux"]["events"], [EVENT])

    def test_an_event_without_its_fields_is_an_error(self):
        broken = linux_run()
        del broken["resim"]["events"][0]["message"]
        with self.assertRaises(sync.SourceError):
            sync.derive_events(qnx_run(), broken, {"durationS": 0.2})
        with self.assertRaises(sync.SourceError):
            sync.derive_events(qnx_run(), {"os": "linux", "resim": {}}, {"durationS": 0.2})

    def test_events_carry_the_length_of_the_recording_they_replayed(self):
        # The span the open loops ran over is the replayed recording's, not the site's night (#266).
        self.assertEqual(sync.derive_events(qnx_run(), linux_run(), {"durationS": 420})["durationS"], 420.0)
        late = linux_run()
        late["resim"]["events"][0]["t"] = 0.3
        with self.assertRaisesRegex(sync.SourceError, r"at 0\.3 s lies outside the 0\.2 s recording"):
            sync.derive_events(qnx_run(), late, {"durationS": 0.2})
        early = qnx_run()
        early["resim"]["events"][0]["t"] = -0.1
        with self.assertRaises(sync.SourceError):
            sync.derive_events(early, linux_run(), {"durationS": 0.2})
        for meta in ({}, {"durationS": 0}, {"durationS": "420"}, {"durationS": True}):
            with self.assertRaisesRegex(sync.SourceError, "not a length in seconds"):
                sync.derive_events(qnx_run(), linux_run(), meta)


class Build(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)
        make_repo(self.root)
        self.log: list[str] = []

    def tearDown(self):
        self.tmp.cleanup()

    def run_tool(self, check: bool, parts=sync.PARTS, radar_tool=None) -> int:
        self.log = []
        return sync.run(self.root, check, log=self.log.append, parts=parts, radar_tool=radar_tool or fake_tool())

    def test_write_then_check(self):
        self.assertEqual(self.run_tool(check=True), 1)
        self.assertEqual(self.run_tool(check=False), 0)
        self.assertEqual(self.run_tool(check=True), 0, self.log)
        copy = self.root / "web/public/qnx/summary.json"
        self.assertEqual(copy.read_bytes(), (self.root / "docs/results/qnx/summary.json").read_bytes())
        manifest = json.loads((self.root / "web/public/qnx/manifest.json").read_text())
        self.assertEqual(manifest["outputs"]["calls.json"],
                         hashlib.sha256((self.root / "web/public/qnx/calls.json").read_bytes()).hexdigest())
        self.assertIn("docs/results/qnx/console.txt", manifest["sources"])
        # The gzip fixture is recorded as the file it is (the provenance check hashes files);
        # its JSON is checked against the run's pin, not written here.
        self.assertEqual(manifest["sources"][str(sync.RECORDING)],
                         hashlib.sha256((self.root / sync.RECORDING).read_bytes()).hexdigest())
        processes = json.loads((self.root / "web/public/qnx/processes.json").read_text())
        gateway = next(p for p in processes["processes"] if p["binary"] == "gateway")
        self.assertEqual(gateway["listen"], "0.0.0.0:7701")
        self.assertIsNone(gateway["registeredName"])

    def test_check_finds_a_changed_source(self):
        self.run_tool(check=False)
        (self.root / "docs/results/qnx/summary.json").write_text('{"closedLoop": {"pass": true}}\n')
        self.assertEqual(self.run_tool(check=True), 1)
        self.assertTrue(any(line.startswith("DIFFERS web/public/qnx/summary.json") for line in self.log))

    def test_check_refuses_events_of_another_length_than_the_replayed_recording(self):
        self.run_tool(check=False)
        path = self.root / "web/public/qnx/events.json"
        events = json.loads(path.read_text())
        self.assertEqual(events["durationS"], 0.2)
        events["durationS"] = 1080.0
        path.write_bytes(sync.dump(events))
        self.assertEqual(self.run_tool(check=True), 1)
        self.assertIn("DIFFERS web/public/qnx/events.json", self.log)

    def published_before_266(self) -> None:
        """The QNX part as published before #266: events.json without the recording's length,
        its manifest line on that file; then msg.rs moves on, as D-07's sources did since the run."""
        self.run_tool(check=False)
        out = self.root / "web/public/qnx"
        events = json.loads((out / "events.json").read_text())
        del events["durationS"]
        (out / "events.json").write_bytes(sync.dump(events))
        manifest = json.loads((out / "manifest.json").read_text())
        manifest["outputs"]["events.json"] = hashlib.sha256((out / "events.json").read_bytes()).hexdigest()
        (out / "manifest.json").write_bytes(sync.dump(manifest))
        msg = self.root / "code/crates/vigil-nodes/src/msg.rs"
        moved = msg.read_text().replace("/// One radar frame.", "/// One radar frame, as the node reads it.")
        self.assertNotEqual(moved, msg.read_text())
        msg.write_text(moved)

    def test_a_narrow_write_changes_its_output_and_its_manifest_line_only(self):
        self.published_before_266()
        out = self.root / "web/public/qnx"
        before = {p.name: p.read_bytes() for p in out.iterdir()}
        self.log = []
        code = sync.run(self.root, False, log=self.log.append, parts=("qnx",), radar_tool=fake_tool(),
                        only=("events.json",))
        self.assertEqual(code, 0, self.log)
        self.assertEqual(json.loads((out / "events.json").read_text())["durationS"], 0.2)
        # Every other file byte for byte, processes.json (its protocol docs from msg.rs) too.
        for name, data in before.items():
            if name not in ("events.json", "manifest.json"):
                self.assertEqual((out / name).read_bytes(), data, name)
        # The manifest: one line changed, events.json's, to the file now published.
        old, new = before["manifest.json"].decode().splitlines(), (out / "manifest.json").read_text().splitlines()
        self.assertEqual(len(old), len(new))
        changed = [(a, b) for a, b in zip(old, new) if a != b]
        sha = hashlib.sha256((out / "events.json").read_bytes()).hexdigest()
        self.assertEqual(len(changed), 1, changed)
        self.assertTrue(changed[0][0].startswith('  "events.json": "'), changed)
        self.assertEqual(changed[0][1], f'  "events.json": "{sha}",')
        # The full check still reports what moved on since the run, as before the narrow write.
        self.assertEqual(self.run_tool(check=True), 1)
        self.assertEqual([line for line in self.log if not line.startswith("ok")],
                         ["DIFFERS web/public/qnx/processes.json", "DIFFERS web/public/qnx/manifest.json",
                          "check: 2 problem(s)"])

    def test_a_narrow_write_refuses_what_it_cannot_write_alone(self):
        self.published_before_266()
        out = self.root / "web/public/qnx"
        before = {p.name: p.read_bytes() for p in out.iterdir()}

        def narrow(*only: str, check: bool = False) -> int:
            self.log = []
            return sync.run(self.root, check, log=self.log.append, parts=("qnx",), radar_tool=fake_tool(),
                            only=only)

        self.assertEqual(narrow("ceiling_radar.json"), 1)
        self.assertIn("--only ceiling_radar.json: the part(s) chosen produce no ceiling_radar.json", self.log[-1])
        self.assertEqual(narrow("manifest.json"), 1)
        self.assertEqual(narrow("events.json", check=True), 2)
        manifest = json.loads(before["manifest.json"])
        del manifest["outputs"]["events.json"]
        (out / "manifest.json").write_bytes(sync.dump(manifest))
        self.assertEqual(narrow("events.json"), 1)
        self.assertIn("lists no events.json", self.log[-1])
        (out / "manifest.json").write_bytes(before["manifest.json"].replace(b"\n ", b"\n  "))
        self.assertEqual(narrow("events.json"), 1)
        self.assertIn("not as this tool writes it", self.log[-1])
        # Nothing written by any of them.
        (out / "manifest.json").write_bytes(before["manifest.json"])
        self.assertEqual({p.name: p.read_bytes() for p in out.iterdir()}, before)

    def test_check_finds_a_stale_output(self):
        self.run_tool(check=False)
        (self.root / "web/public/qnx/old.json").write_text("{}")
        self.assertEqual(self.run_tool(check=True), 1)
        self.assertTrue(any(line.startswith("STALE") for line in self.log))

    def test_a_new_closed_loop_report_is_published(self):
        (self.root / "docs/results/qnx/closed_loop_qnx_report.json").write_text('{"match": {"pass": true}}\n')
        self.run_tool(check=False)
        self.assertTrue((self.root / "web/public/qnx/closed_loop_qnx_report.json").exists())

    def test_the_radar_file_is_the_tools_output_and_its_manifest_names_the_tool(self):
        self.run_tool(check=False)
        published = json.loads((self.root / "web/public/radar/ceiling_radar.json").read_text())
        self.assertEqual(published["generator"], "vigil-vitals-lab vigil_radar_config_json")
        self.assertEqual(published["snrCurve"]["points"][0]["snrDb"], 45.5)
        self.assertNotIn("provenance", published)
        manifest = json.loads((self.root / "web/public/radar/manifest.json").read_text())
        self.assertEqual(manifest["command"], sync.RADAR_TOOL_RUN)
        self.assertEqual(list(manifest["sources"]), [str(sync.RADAR_TOOL_SRC)])
        # The QNX manifest keeps vigil-core's radar.rs (the frame rate the radar calls are rated at).
        qnx = json.loads((self.root / "web/public/qnx/manifest.json").read_text())
        self.assertIn("code/crates/vigil-core/src/radar.rs", qnx["sources"])
        self.assertNotIn(str(sync.RADAR_TOOL_SRC), qnx["sources"])

    def test_a_new_commit_alone_changes_nothing(self):
        self.run_tool(check=False)
        self.assertEqual(self.run_tool(check=True, radar_tool=fake_tool(commit="0123abc")), 0, self.log)

    def test_check_finds_a_moved_radar_value(self):
        self.run_tool(check=False)
        self.assertEqual(self.run_tool(check=True, radar_tool=fake_tool(rangeM=[0.3, 2.6])), 1)
        differs = [line for line in self.log if line.startswith("DIFFERS")]
        self.assertEqual(differs, ["DIFFERS web/public/radar/ceiling_radar.json", "DIFFERS web/public/radar/manifest.json"])

    def test_the_radar_part_alone_leaves_the_qnx_files_alone(self):
        self.assertEqual(self.run_tool(check=False, parts=("radar",)), 0, self.log)
        self.assertTrue((self.root / "web/public/radar/ceiling_radar.json").exists())
        self.assertFalse((self.root / "web/public/qnx").exists())
        self.assertEqual(self.run_tool(check=True, parts=("radar",)), 0, self.log)
        self.assertEqual(self.run_tool(check=True), 1)

    def test_a_failing_radar_tool_writes_nothing(self):
        def broken(root):
            raise sync.SourceError("vigil_radar_config_json failed (exit 101): panicked")
        self.assertEqual(self.run_tool(check=False, radar_tool=broken), 1)
        self.assertIn("panicked", self.log[-1])
        self.assertFalse((self.root / "web/public").joinpath("radar").exists())

    def test_a_different_recording_is_refused(self):
        (self.root / sync.RECORDING).write_bytes(gzip.compress(b'{"meta": {"durationS": 1}}', mtime=0))
        self.assertEqual(self.run_tool(check=False), 1)
        self.assertIn("not the recording the QNX run replayed", self.log[-1])
        self.assertFalse((self.root / "web/public/qnx").exists())


CRATES = {
    # The closed loop's driver: a path dependency, a workspace one, a target-specific one,
    # a crates.io one (not ours) and a dev-dependency (not in the binaries).
    "code/crates/vigil-hil/Cargo.toml": '[package]\nname = "vigil-hil"\n[dependencies]\nserde = "1"\n'
                                        'vigil-nodes = { path = "../vigil-nodes" }\nvigil-core.workspace = true\n'
                                        '[target.\'cfg(unix)\'.dependencies]\nvigil-unix = { path = "../vigil-unix" }\n'
                                        '[dev-dependencies]\nvigil-dev = { path = "../vigil-dev" }\n',
    "code/crates/vigil-hil/src/lib.rs": "pub fn run() {}\n",
    "code/crates/vigil-nodes/Cargo.toml": '[package]\nname = "vigil-nodes"\n[dependencies]\n'
                                          'vigil-core = { workspace = true }\n[dev-dependencies]\n'
                                          'vigil-hil = { path = "../vigil-hil" }\n',
    "code/crates/vigil-core/Cargo.toml": '[package]\nname = "vigil-core"\n',
    "code/crates/vigil-core/src/lib.rs": "pub const X: u32 = 1;\n",
    # Back to the driver (cargo would refuse it; the walk must still end).
    "code/crates/vigil-unix/Cargo.toml": '[package]\nname = "vigil-unix"\n[dependencies]\n'
                                         'vigil-hil = { path = "../vigil-hil" }\n',
    "code/crates/vigil-dev/Cargo.toml": '[package]\nname = "vigil-dev"\n',
    "code/Cargo.toml": '[workspace]\nmembers = []\n[workspace.dependencies]\n'
                       'vigil-core = { path = "crates/vigil-core" }\nserde = "1"\n',
}
CLOSURE = ["code/crates/vigil-core", "code/crates/vigil-hil", "code/crates/vigil-nodes", "code/crates/vigil-unix"]


class CrateTracking(unittest.TestCase):
    """The closed-loop crates: their closure, their digests, the run's record and what changed."""

    def setUp(self):
        git_env.own_repo(self)  # neither its git nor sync.py's on the repository inherits a GIT_DIR (#205)
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)
        make_repo(self.root)
        for rel, text in CRATES.items():
            (self.root / rel).parent.mkdir(parents=True, exist_ok=True)
            (self.root / rel).write_text(text)
        self.git("init", "-q")
        self.git("add", "-A")
        self.git("commit", "-q", "-m", "run")
        self.head = self.git("rev-parse", "HEAD").strip()
        self.run_manifest({"commit": self.head, "dirty": False})

    def tearDown(self):
        self.tmp.cleanup()

    def git(self, *args: str) -> str:
        return subprocess.run(["git", "-C", str(self.root), "-c", "user.name=t", "-c", "user.email=t@t",
                               "-c", "commit.gpgsign=false", *args], check=True, capture_output=True).stdout.decode()

    def run_manifest(self, first: dict) -> None:
        # Not committed: a run writes its results after its commit, as hil.sh does.
        (self.root / sync.QNX_RESULTS / sync.RUN_MANIFEST).write_text(json.dumps(first) + '\n{"step": "exit"}\n')

    def test_the_digest_rule_is_the_shared_vector(self):
        # vigil-hw's export.rs is held to the same vector (the_digest_rule_is_the_shared_vector).
        vector = json.loads((Path(__file__).resolve().parent / "dir_digest_vector.json").read_text())
        self.assertEqual(vector["rule"], sync.DIGEST_RULE)
        files = {p: hashlib.sha256(c.encode()).hexdigest() for p, c in vector["files"].items()}
        self.assertEqual(sync.digest_lines(files), vector["digest"])

    def test_the_closure_follows_path_and_workspace_dependencies_only(self):
        self.assertEqual([str(c) for c in sync.crate_closure(self.root)], CLOSURE)

    def test_a_digest_follows_tracked_content_only(self):
        core = Path("code/crates/vigil-core")
        before = sync.dir_digest(self.root, core)
        self.assertTrue(before.startswith("dir:") and len(before) == 4 + 64)
        (self.root / core / "notes.txt").write_text("untracked\n")
        self.assertEqual(sync.dir_digest(self.root, core), before, "an untracked file does not count")
        (self.root / core / "src/lib.rs").write_text("pub const X: u32 = 2;\n")
        changed = sync.dir_digest(self.root, core)
        self.assertNotEqual(changed, before, "a tracked file's content counts")
        self.git("add", str(core / "notes.txt"))
        self.assertNotEqual(sync.dir_digest(self.root, core), changed, "a newly tracked file counts")
        # The rule as stated: one '<sha256>  <path>' line per tracked file, sorted.
        files = sorted(["code/crates/vigil-core/Cargo.toml", "code/crates/vigil-core/notes.txt",
                        "code/crates/vigil-core/src/lib.rs", "code/crates/vigil-core/src/radar.rs"])
        lines = "".join(f"{hashlib.sha256((self.root / f).read_bytes()).hexdigest()}  {f}\n" for f in files)
        self.assertEqual(sync.dir_digest(self.root, core), "dir:" + hashlib.sha256(lines.encode()).hexdigest())

    def test_the_record_is_the_runs_crates_at_its_commit(self):
        record = json.loads(sync.record_crates(self.root))
        self.assertEqual(record["commit"], self.head)
        self.assertEqual(list(record["crates"]), CLOSURE)
        self.assertEqual(record["crates"]["code/crates/vigil-core"],
                         sync.dir_digest(self.root, Path("code/crates/vigil-core")))

    def test_the_record_is_refused_where_it_would_not_be_what_ran(self):
        self.run_manifest({"commit": "0" * 40, "dirty": False})
        with self.assertRaisesRegex(sync.SourceError, "record the crates in the run's own tree"):
            sync.record_crates(self.root)
        self.run_manifest({"commit": self.head, "dirty": True})
        with self.assertRaisesRegex(sync.SourceError, "did not record clean code"):
            sync.record_crates(self.root)
        self.run_manifest({"commit": self.head, "dirty": False})
        (self.root / "code/crates/vigil-core/src/lib.rs").write_text("pub const X: u32 = 3;\n")
        with self.assertRaisesRegex(sync.SourceError, "uncommitted changes"):
            sync.record_crates(self.root)

    def test_the_manifest_carries_the_crates_as_evidence_not_sources(self):
        (self.root / sync.QNX_RESULTS / sync.CRATES_RECORD).write_bytes(sync.record_crates(self.root))
        self.assertEqual(sync.run(self.root, check=False, log=lambda _: None, radar_tool=fake_tool()), 0)
        manifest = json.loads((self.root / "web/public/qnx/manifest.json").read_text())
        self.assertEqual(manifest["commit"], self.head)
        self.assertEqual(list(manifest["evidence"]), CLOSURE)
        self.assertFalse(set(manifest["evidence"]) & set(manifest["sources"]), "the crates are not blocking sources")
        # radar.rs, inside a crate the loop ran, stays a blocking source of its own.
        self.assertIn("code/crates/vigil-core/src/radar.rs", manifest["sources"])
        self.assertIn(f"docs/results/qnx/{sync.CRATES_RECORD}", manifest["sources"])
        self.assertIn(sync.CRATES_RECORD, manifest["outputs"])
        # A later change to a crate the loop ran, and a new dependency, show; the sync check does not move.
        ran = {"commit": manifest["commit"], "crates": manifest["evidence"]}
        self.assertEqual(sync.changed_crates(self.root, ran), {"commit": self.head, "crates": 4, "changed": [], "added": []})
        (self.root / "code/crates/vigil-core/src/lib.rs").write_text("pub const X: u32 = 4;\n")
        hil = self.root / "code/crates/vigil-hil/Cargo.toml"
        hil.write_text(hil.read_text().replace("[dev-dependencies]", 'vigil-dev = { path = "../vigil-dev" }\n[dev-dependencies]', 1))
        self.git("add", "-A")
        self.assertEqual(sync.changed_crates(self.root, ran),
                         {"commit": self.head, "crates": 4, "changed": ["code/crates/vigil-core", "code/crates/vigil-hil"],
                          "added": ["code/crates/vigil-dev"]})
        self.assertEqual(sync.run(self.root, check=True, log=lambda _: None, radar_tool=fake_tool()), 0)

    def test_without_a_record_the_manifest_is_as_before(self):
        self.assertEqual(sync.run(self.root, check=False, log=lambda _: None, radar_tool=fake_tool()), 0)
        manifest = json.loads((self.root / "web/public/qnx/manifest.json").read_text())
        self.assertEqual(list(manifest), ["generator", "sources", "outputs"])


class RealRepository(unittest.TestCase):
    def test_published_copies_match_the_sources(self):
        log: list[str] = []
        status = sync.run(sync.ROOT, check=True, log=log.append)
        self.assertEqual(status, 0, "\n".join(log))


if __name__ == "__main__":
    unittest.main()
