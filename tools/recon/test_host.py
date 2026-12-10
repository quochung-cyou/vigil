"""host.py: a step's record is written whether the step succeeds or fails.

    python -I tools/recon/test_host.py
"""

from __future__ import annotations

import hashlib
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]  # this checkout's root
sys.path.insert(0, str(HERE))

import host  # noqa: E402


class RunRecorded(unittest.TestCase):
    def test_a_successful_step_records_command_commit_host_and_load(self):
        with tempfile.TemporaryDirectory() as d:
            rec_path = Path(d) / "steps" / "ok.json"
            host.run_recorded([sys.executable, "-I", "-c", "pass"], rec_path, ROOT)
            rec = json.loads(rec_path.read_text())
        self.assertEqual(rec["exit_status"], 0)
        self.assertEqual(rec["command"][-1], "pass")
        self.assertEqual(len(rec["load_average_1_5_15_start"]), 3)
        self.assertEqual(len(rec["load_average_1_5_15_end"]), 3)
        self.assertGreaterEqual(rec["wall_seconds"], 0.0)
        self.assertTrue(rec["host"]["cpu"])
        self.assertEqual(len(rec["code"]["head"]), 40)  # this checkout is a git work tree
        self.assertIn(rec["code"]["uncommitted"], (True, False))
        self.assertIn(rec["code"]["clean"], (True, False))
        self.assertEqual(rec["programs_sha256"][sys.executable], host.file_sha256(Path(sys.executable)))

    def test_the_record_hashes_the_program_and_its_script(self):
        with tempfile.TemporaryDirectory() as d:
            script = Path(d) / "step.py"
            script.write_text("print('step')\n")
            rec_path = Path(d) / "steps" / "s.json"
            host.run_recorded([sys.executable, "-I", script], rec_path, ROOT)
            progs = json.loads(rec_path.read_text())["programs_sha256"]
        self.assertEqual(progs[str(script)], hashlib.sha256(b"print('step')\n").hexdigest())
        self.assertEqual(set(progs), {sys.executable, str(script)})
        self.assertEqual(host.programs(["no-such-program-xyz"]), {})

    def test_a_failing_step_is_recorded_then_raises(self):
        with tempfile.TemporaryDirectory() as d:
            rec_path = Path(d) / "steps" / "bad.json"
            with self.assertRaises(subprocess.CalledProcessError):
                host.run_recorded([sys.executable, "-I", "-c", "raise SystemExit(3)"], rec_path, HERE)
            self.assertEqual(json.loads(rec_path.read_text())["exit_status"], 3)

    def test_outside_a_checkout_the_commit_is_empty(self):
        with tempfile.TemporaryDirectory() as d:
            self.assertEqual(host.code_state(Path(d))["head"], "")

    def test_a_directory_inside_a_work_tree_is_not_its_root(self):
        # Ledger N-29: git would answer for the enclosing work tree; the state is unknown instead.
        s = host.code_state(HERE)
        self.assertEqual((s["head"], s["uncommitted"], s["clean"]), ("", None, None))
        self.assertEqual(len(host.code_state(ROOT)["head"]), 40)


if __name__ == "__main__":
    unittest.main()
