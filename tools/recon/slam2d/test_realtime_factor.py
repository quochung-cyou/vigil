"""Self-test of realtime_factor.py on a hand-made CARMEN log and run records.

    python -I tools/recon/slam2d/test_realtime_factor.py
"""

import json
import os
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import realtime_factor as R  # noqa: E402


class RTF(unittest.TestCase):
    def test_span_from_the_laser_ipc_timestamps(self):
        with tempfile.TemporaryDirectory() as d:
            clf = os.path.join(d, "x.clf")
            with open(clf, "w") as f:
                f.write("# comment\nPARAM robot_x 0\n")
                f.write("ODOM 0 0 0 0 0 0 5.0 host 0.0\n")  # not a laser: not in the span
                f.write("FLASER 3 1 1 1 0 0 0 0 0 0 10.5 host 0.1\n")
                f.write("ROBOTLASER1 0 -1.57 3.14 0.017 80 0.01 0 3 1 1 1 0 0 0 0 0 0 0 0 0 0 0 0 0 0 11.0 host 0.2\n")
                f.write("FLASER 3 1 1 1 0 0 0 0 0 0 40.5 host 30.1\n")
                f.write("ODOM 0 0 0 0 0 0 99.0 host 0.0\n")
            s = R.clf_span(clf)
            self.assertEqual((s["first_laser_ipc_timestamp"], s["last_laser_ipc_timestamp"], s["span_s"], s["laser_messages"]), (10.5, 40.5, 30.0, 3))
            run = os.path.join(d, "x.json")
            with open(run, "w") as f:
                json.dump({"runtime": {"thread_cpu_s": 15.0, "with_finish_wall_s": 16.0, "log_duration_s": 30.0}, "config": {"map_half_extent_m": 300.0},
                           "input": {"scan_timing": "instant"}, "keyframes": 7, "loop_closures": [{}, {}]}, f)
            # T1's earlier step-record naming and run_t1.py's both read.
            for i, rec in enumerate(({"exit_code": 0, "wall_s": 17.0}, {"exit_status": 0, "wall_seconds": 17.0, "slam_log_bin": {"sha256": "ab" * 32}})):
                step = os.path.join(d, f"s{i}.json")
                with open(step, "w") as f:
                    json.dump(rec, f)
                e = R.entry("x", clf, run, step)
                self.assertEqual((e["rtf_cpu"], e["step_wall_s"], e["step_exit"], e["loop_closures"], e["scan_timing"]), (0.5, 17.0, 0, 2, "instant"))
            out = os.path.join(d, "rtf.json")
            self.assertEqual(R.main(["--entry", f"x={clf},{run},{step}", "--out", out, "--markdown", os.path.join(d, "rtf.md")]), 0)
            with open(os.path.join(d, "rtf.md")) as f:
                self.assertIn("| x | 30.000 (10.500000 → 40.500000) | 3 | 15.0 | 0.500 |", f.read())
            # T1's binary named its instantaneous diagnostic only by the padding.
            self.assertEqual(R.scan_timing({"input": {"pad": 20, "scans": "DIAGNOSTIC …"}}), "instant")
            self.assertEqual(R.scan_timing({"input": {"scans": "as logged"}}), "c1")
            self.assertEqual(R.scan_timing({}), "c1")
            with open(clf, "w") as f:
                f.write("ODOM 0 0 0 0 0 0 5.0 host 0.0\n")
            with self.assertRaises(ValueError):
                R.clf_span(clf)


if __name__ == "__main__":
    unittest.main()
