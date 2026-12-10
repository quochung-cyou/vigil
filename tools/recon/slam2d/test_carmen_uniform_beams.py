"""Self-test of carmen_uniform_beams.py on a hand-made log whose messages mix layouts the way
fr-clinic's do (an interlaced sweep: one message with one beam more, the others starting a
fraction of the resolution later). No dataset.

    python -I tools/recon/slam2d/test_carmen_uniform_beams.py
"""

import json
import math
import os
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import carmen_uniform_beams as U  # noqa: E402

R = 0.1  # rad per beam, as logged
TAIL = "0.22 0 0 1 2 0.3 1 2 0.3 0 0 0 0 0 {t} host {t}"


def robotlaser(start, n, readings, t, maxr="9.9", rem="0"):
    return f"ROBOTLASER1 0 {start} {R * (n - 1) + R} {R} {maxr} 0.01 0 {n} {' '.join(readings)} {rem} {TAIL.format(t=t)}\n"


def mixed_log(path, extra=""):
    lines = ["# a comment\n", "PARAM robot_frontlaser_offset 0.22\n",
             robotlaser(-0.15, 4, ["1.0", "2.0", "9.910", "4.0"], 1.0),
             "ODOM 1 2 0.3 0 0 0 1.05 host 1.05\n",
             robotlaser(-0.125, 3, ["5.0", "6.0", "7.0"], 2.0),
             robotlaser(-0.1, 3, ["8.0", "9.910", "1.5"], 3.0),
             robotlaser(-0.075, 3, ["2.5", "3.5", "4.5"], 4.0), extra]
    with open(path, "w") as f:
        f.writelines(lines)


class Adapter(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.d = tmp.name
        self.clf = os.path.join(self.d, "m.clf")
        mixed_log(self.clf)

    def test_layouts_are_counted_as_logged(self):
        L = U.layouts(self.clf)
        self.assertEqual((L["laser_messages"], L["beam_counts"], L["mixed_beam_counts"], len(L["layouts"])), (4, {"3": 3, "4": 1}, True, 4))
        fl = os.path.join(self.d, "f.clf")
        with open(fl, "w") as f:
            f.write("FLASER 3 1 2 3 0 0 0 0 0 0 1.0 host 1.0\nFLASER 3 1 2 3 0 0 0 0 0 0 2.0 host 2.0\n")
        self.assertEqual((U.layouts(fl)["beam_counts"], U.layouts(fl)["mixed_layouts"]), ({"3": 2}, False))

    def test_every_reading_keeps_its_declared_angle_on_one_grid(self):
        out = os.path.join(self.d, "u.clf")
        rec = U.adapt(self.clf, out)
        g = rec["grid"]
        self.assertEqual((g["offsets"], g["slots"]), (4, 13))
        self.assertAlmostEqual(g["step"], 0.025)
        self.assertAlmostEqual(g["start_angle"], -0.15)
        self.assertEqual((rec["invalid_reading"], rec["messages"], rec["padded_slots"]), ("9.910", 4, 4 * 13 - 13))
        self.assertLess(rec["largest_angle_move_rad"], 1e-12)
        with open(self.clf) as a, open(out) as b:
            src, dst = a.readlines(), b.readlines()
        self.assertEqual(len(src), len(dst))
        for s, d in zip(src, dst):
            if not s.startswith("ROBOTLASER1"):
                self.assertEqual(s, d)  # every other line byte for byte
                continue
            ts, td = s.split(), d.split()
            n = int(ts[8])
            self.assertEqual(int(td[8]), 13)
            self.assertAlmostEqual(float(td[2]), -0.15)
            self.assertAlmostEqual(float(td[4]), 0.025)
            self.assertEqual(ts[1], td[1])
            self.assertEqual(ts[5:8], td[5:8])
            self.assertEqual(ts[9 + n:], td[9 + 13:])  # remissions, poses, times as they were
            for i in range(n):  # each reading at its own declared angle
                ang = float(ts[2]) + i * R
                j = round((ang + 0.15) / 0.025)
                self.assertEqual(td[9 + j], ts[9 + i])
                self.assertTrue(math.isclose(float(td[2]) + j * float(td[4]), ang, abs_tol=1e-12))
            filled = {round((float(ts[2]) + i * R + 0.15) / 0.025) for i in range(n)}
            self.assertTrue(all(td[9 + j] == "9.910" for j in range(13) if j not in filled))
        after = U.layouts(out)
        self.assertEqual((after["beam_counts"], after["mixed_layouts"]), ({"13": 4}, False))
        self.assertEqual(U.main(["adapt", "--clf", self.clf, "--out", out, "--record", os.path.join(self.d, "r.json")]), 0)
        with open(os.path.join(self.d, "r.json")) as f:
            self.assertEqual(json.load(f)["carmen_sources"]["readlog.c"]["sha256"], None)  # no --carmen-docs given

    def test_refused_not_guessed(self):
        def refused(path):
            with self.assertRaises(ValueError):
                U.adapt(path, os.path.join(self.d, "x.clf"))

        p = os.path.join(self.d, "r.clf")
        with open(p, "w") as f:  # another resolution
            f.write(robotlaser(-0.15, 4, ["1", "2", "3", "4"], 1.0) + robotlaser(-0.1, 3, ["1", "2", "3"], 2.0).replace(f" {R} 9.9 ", " 0.05 9.9 "))
        refused(p)
        mixed_log(p, robotlaser(-0.15, 4, ["1", "2", "3", "9.95"], 5.0))  # a second value above maximum_range
        refused(p)
        mixed_log(p, robotlaser(-0.15, 4, ["1", "2", "3", "4"], 5.0, rem="4 1 1 1 1"))  # remissions
        refused(p)
        mixed_log(p, robotlaser(-0.11, 3, ["1", "2", "3"], 5.0))  # an uneven start offset
        refused(p)
        mixed_log(p, "FLASER 3 1 2 3 0 0 0 0 0 0 6.0 host 6.0\n")
        refused(p)
        with self.assertRaises(SystemExit):
            U.main(["adapt", "--clf", self.clf, "--out", self.clf, "--record", os.path.join(self.d, "r.json")])


if __name__ == "__main__":
    unittest.main()
