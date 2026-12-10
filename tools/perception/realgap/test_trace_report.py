"""Self-test of trace_report.py on hand-made steps (no data)."""

import unittest

import trace_report as t


def person(posture, conf=0.9, area=500, role="Staff", track=0):
    return {"posture": posture, "confidence": conf, "area_px": area, "role": role, "track": track}


def step(frame, label, people, state="Standing", seq="fall-01"):
    return {"sequence": seq, "frame": frame, "t": frame / 30.0, "label": label, "people": people, "resident_state": state}


class Summary(unittest.TestCase):
    def test_floor_rule(self):
        self.assertTrue(t.floor_said([person("Walking"), person("LyingOnFloor", 0.5)]))
        self.assertFalse(t.floor_said([person("LyingOnFloor", 0.49), person("Standing")]))
        self.assertTrue(t.floor_said([person("SittingOnFloor", 0.7)]))
        self.assertFalse(t.floor_said([]))

    def test_counts_by_label(self):
        steps = [
            step(1, -1, []),
            step(7, -1, [person("Walking", area=900), person("LyingOnFloor", area=200, track=1)]),
            step(13, 0, [person("Standing")]),
            step(19, 1, [person("LyingOnFloor", area=1500, role="Resident")], "LyingOnFloor"),
            step(25, 1, [person("SittingOnFloor", 0.3, area=1400)], "LyingOnFloor"),
        ]
        s = t.summarise(steps)
        a, f, b = s["by_label"]["not lying"], s["by_label"]["falling"], s["by_label"]["lying"]
        self.assertEqual((a["steps"], a["people_max"], a["steps_more_than_one"], a["steps_none"], a["floor_said"]), (2, 2, 1, 1, 1))
        self.assertAlmostEqual(a["people_mean"], 1.0)
        self.assertEqual(a["largest_posture"], {"Walking": 1, "none": 1})
        self.assertEqual(f["steps"], 1)
        self.assertEqual((b["floor_said"], b["largest_posture"]), (1, {"LyingOnFloor": 1, "SittingOnFloor": 1}))
        self.assertEqual(s["roles"], {"Resident": 1, "Staff": 4})
        self.assertAlmostEqual(s["first_lying_t"], 19 / 30)
        self.assertAlmostEqual(s["first_floor_state_t"], 19 / 30)

    def test_report_pools_and_renders(self):
        seqs = {"fall-01": [step(1, -1, []), step(7, 1, [person("LyingOnFloor")], "LyingOnFloor")], "fall-02": [step(1, -1, [person("Walking")], seq="fall-02")]}
        r = t.report(seqs)
        self.assertEqual(r["pooled"]["by_label"]["not lying"]["steps"], 2)
        md = t.markdown(r)
        self.assertEqual(md.count("\n| fall-0"), 2)
        self.assertIn("| pooled |", md)


if __name__ == "__main__":
    unittest.main()
