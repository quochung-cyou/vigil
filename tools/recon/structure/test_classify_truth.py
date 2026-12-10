"""Tests of the A2.2 tool. Run as a script with --classify, this file stands in for the product's
`vigil_recon_eval --classify` (a toy rule, only to test the plumbing)."""
from __future__ import annotations

import json
import sys
import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import classify_truth as ct  # noqa: E402


def stub(path: str) -> None:
    """Toilet if 0.55-0.75 long and 0.70-0.85 tall, else Table; Bathroom rooms make everything a Sink."""
    out = []
    for b in json.loads(Path(path).read_text()):
        kind = "Sink" if b["room"] == "Bathroom" else ("Toilet" if 0.55 <= b["long"] <= 0.75 and 0.70 <= b["height"] <= 0.85 else "Table")
        out.append({"kind": kind, "score": 1.0, "alternative": None})
    print(json.dumps(out))


STUB = [sys.executable, "-I", str(Path(__file__).resolve())]


class ClassifyTruth(unittest.TestCase):
    def test_confusion_shares_and_rooms(self):
        with tempfile.TemporaryDirectory() as t:
            t = Path(t)
            for scan, bath, inst in (("1", True, [("toilet", 0.7, 0.4, 0.8), ("bathtub", 1.6, 0.7, 0.6)]),
                                     ("2", False, [("cabinet", 0.6, 0.5, 0.75), ("sink", 0.5, 0.4, 0.2)])):
                (t / "ark" / scan).mkdir(parents=True)
                (t / "ark" / scan / "gt.json").write_text(json.dumps({"scene": scan, "bathroom": bath, "instances": [
                    {"class": c, "long": lo, "short": s, "height": h, "box": {"z": [0.6 if c == "sink" else 0.0, (0.6 if c == "sink" else 0.0) + h]}}
                    for c, lo, s, h in inst]}))
            (t / "rep" / "room0" / "gt").mkdir(parents=True)
            (t / "rep" / "room0" / "gt" / "gt.json").write_text(json.dumps({"scene": "room0", "instances": [
                {"class": "indoor-plant", "box": {"size": [0.6, 0.6], "z": [0, 1.2]}},
                {"class": "vase", "box": {"size": [0.2, 0.2], "z": [0, 0.3]}}]}))
            res = ct.classify_all(STUB, ct.arkit_boxes(t / "ark", None), ct.replica_boxes(t / "rep"))
        a = res["arkitscenes, room None"]
        self.assertEqual(a["boxes"], 4)
        self.assertEqual(a["confusion"]["toilet"], {"Toilet": 1})
        self.assertEqual(a["named_correctly"]["toilet"]["share"], 1.0)
        self.assertEqual(a["named_correctly"]["sink"]["share"], 0.0)
        self.assertIsNone(a["named_correctly"]["bed"]["share"])
        self.assertEqual(a["called"]["Toilet"], {"cabinet": {"Toilet": 1}})
        b = res["arkitscenes bathroom scans, room Bathroom"]
        self.assertEqual(b["boxes"], 2)
        self.assertEqual(b["called"]["Sink"], {"bathtub": {"Sink": 1}, "toilet": {"Sink": 1}})
        r = res["replica, room None"]
        self.assertEqual(r["boxes"], 1)  # the vase has no mapped class
        self.assertEqual(r["confusion"], {"indoor-plant": {"Table": 1}})
        # The ungated row: a basin 0.2 m tall whose top is 0.8 m up is measured at 0.8 m.
        u = res["UNGATED top above floor: arkitscenes, room None"]
        self.assertEqual(u["boxes"], 4)
        sink = [k for k in u["confusion"]["sink"]]
        self.assertEqual(sink, ["Table"])  # the stub's rule: 0.5 m long is no toilet either way
        self.assertEqual(res["UNGATED top above floor: replica, room None"]["boxes"], 1)


if __name__ == "__main__":
    if sys.argv[1:2] == ["--classify"]:
        stub(sys.argv[2])
    else:
        unittest.main()
