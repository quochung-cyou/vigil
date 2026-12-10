"""Tests of the R1 scorer."""
from __future__ import annotations

import json
import tempfile
import unittest
from pathlib import Path

import score_r1


class R1(unittest.TestCase):
    def test_rates_hard_negatives_and_names(self):
        with tempfile.TemporaryDirectory() as t:
            t = Path(t)
            scans = {  # scan: (bathroom, classes, product room kinds or None for no run, left out)
                "1": (True, {"toilet": 1}, ["Bathroom", "Living"], None),
                "2": (True, {"bathtub": 1}, ["Bedroom"], None),
                "3": (False, {"sink": 1}, ["Bathroom"], None),
                "4": (False, {"bed": 1}, [None], None),
                "5": (False, {"table": 1}, None, None),
                "6": (True, {"toilet": 1}, ["Bathroom"], "pose check 0.05 m median, over 0.02"),
            }
            for s, (bath, classes, kinds, out) in scans.items():
                (t / "gt" / s).mkdir(parents=True)
                (t / "gt" / s / "gt.json").write_text(json.dumps({"scene": s, "bathroom": bath, "classes_found": classes, "left_out": out}))
                if kinds is not None:
                    (t / "runs" / s).mkdir(parents=True)
                    (t / "runs" / s / "sm.json").write_text(json.dumps({"rooms": [{"kind": k} for k in kinds]}))
            score_r1.main(["--gt", str(t / "gt"), "--sitemap", str(t / "runs" / "{scan}" / "sm.json"), "--out", str(t / "r.json"), "--note", "bin=x=1"])
            r = json.loads((t / "r.json").read_text())
        self.assertEqual((r["bathroom_scans"], r["other_scans"]), (2, 2))
        self.assertEqual(r["called_of_bathrooms"], 0.5)
        self.assertEqual(r["called_of_others"], 0.5)
        self.assertEqual((r["hard_negatives"], r["called_of_hard_negatives"]), (1, 1.0))
        self.assertFalse(r["pass"])
        self.assertEqual(r["no_product_run"], ["5"])
        self.assertEqual(r["provenance"], {"bin": "x=1"})
        self.assertEqual(list(r["left_out"]), ["6"])
        st = r["structure"]
        self.assertEqual(st["maps"], 4)
        self.assertEqual(st["maps_by_room_count"], {"0": 0, "1": 3, "2": 1, "more": 0})
        self.assertEqual(st["published_room_kinds"], {"Bathroom": 2, "Bedroom": 1, "Living": 1, "none": 1})
        one = next(s for s in r["scans"] if s["scan"] == "1")
        self.assertEqual((one["rooms"], one["room_kinds"], one["doors"]), (2, ["Bathroom", "Living"], 0))

    def test_map_structure_and_its_summary(self):
        sm = {"rooms": [{"kind": None, "areaM2": 2.0}, {"kind": "Living", "areaM2": 6.5}], "doors": [{}, {}]}
        s = score_r1.map_structure(sm)
        self.assertEqual(s, {"rooms": 2, "room_areas_m2": [2.0, 6.5], "room_kinds": [None, "Living"], "doors": 2})
        rows = [s, score_r1.map_structure({"rooms": [], "doors": []}),
                score_r1.map_structure({"rooms": [{"kind": "Bedroom", "areaM2": 6.01}] * 3, "doors": [{}]})]
        st = score_r1.structure_summary(rows)
        self.assertEqual(st["maps_by_room_count"], {"0": 1, "1": 0, "2": 1, "more": 1})
        self.assertEqual(st["maps_with_a_room_2_6_m2"], 1)  # 2.0 counts (inclusive), 6.01 and 6.5 do not
        self.assertEqual(st["maps_with_a_door"], 2)
        self.assertEqual(st["published_room_kinds"], {"Bedroom": 3, "Living": 1, "none": 1})

    def test_thresholds(self):
        rows = [{"bathroom": True, "has_sink": False, "called": i < 7} for i in range(10)] + \
               [{"bathroom": False, "has_sink": False, "called": i < 1} for i in range(10)]
        self.assertTrue(score_r1.score(rows)["pass"])
        rows[-9]["called"] = True
        self.assertFalse(score_r1.score(rows)["pass"])


if __name__ == "__main__":
    unittest.main()
