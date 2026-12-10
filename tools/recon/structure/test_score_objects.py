"""Tests of the O1 scorer on hand-made ground truth, site maps and baseline boxes."""
from __future__ import annotations

import json
import tempfile
import unittest
from pathlib import Path

import numpy as np

import score_objects as so


def gt_inst(i, cls, kind, cx, cy, l, w, h, yaw=0.0, npk=False):
    return {"id": i, "class": cls, "kind": kind, "no_product_kind": npk,
            "box": {"centre": [cx, cy], "size": [l, w], "yaw": yaw, "z": [0.0, h]}}


def item(i, kind, score, cx, cy, l, w, h, yaw=0.0):
    return {"item": {"id": f"item-{i}", "kind": kind, "position": [cx, cy], "yawRad": yaw, "sizeM": [l, w, h], "movable": False},
            "roomId": "room-1", "kindScore": score, "alternative": None, "heightMeasured": True}


def sitemap(items):
    return {"format": "vigil-sitemap/1", "furniture": items}


class Scorer(unittest.TestCase):
    def test_voc_all_point_ap(self):
        self.assertAlmostEqual(so.voc_ap(np.array([0.5, 0.5, 1.0]), np.array([1.0, 0.5, 2 / 3])), 0.5 + 0.5 * 2 / 3)
        self.assertAlmostEqual(so.voc_ap(np.array([1.0]), np.array([1.0])), 1.0)

    def test_greedy_by_score_one_match_per_truth(self):
        gt = {"instances": [gt_inst(1, "toilet", "Toilet", 0, 0, 0.7, 0.4, 0.8)]}
        dets = sitemap([item(1, "Toilet", 0.6, 0.02, 0, 0.7, 0.4, 0.8), item(2, "Toilet", 0.9, 0.0, 0.0, 0.68, 0.4, 0.75)])
        r = so.score([("a", gt, dets)])
        t = r["kinds"]["Toilet"]["@0.25"]
        self.assertEqual((t["tp"], t["precision"], t["recall"]), (1, 0.5, 1.0))
        # The higher score (item-2) is ranked first and takes the match: precision 1 at recall 1.
        self.assertAlmostEqual(t["ap"], 1.0)
        self.assertFalse(r["kinds"]["Toilet"]["gated"])
        self.assertIsNone(r["gate"]["Toilet"]["pass"])

    def test_a_vote_net_style_false_positive_when_the_best_truth_is_taken(self):
        gt = {"instances": [gt_inst(1, "sink", "Sink", 0, 0, 0.6, 0.45, 0.85), gt_inst(2, "sink", "Sink", 0.5, 0, 0.6, 0.45, 0.85)]}
        # Both detections overlap sink 1 best; the second is a false positive although sink 2 is free.
        dets = sitemap([item(1, "Sink", 0.9, 0.0, 0, 0.6, 0.45, 0.85), item(2, "Sink", 0.8, 0.15, 0, 0.6, 0.45, 0.85)])
        t = so.score([("a", gt, dets)])["kinds"]["Sink"]["@0.25"]
        self.assertEqual(t["tp"], 1)

    def test_chairs_tables_no_product_kind_and_confusion(self):
        gt = {"instances": [
            gt_inst(1, "chair", "chair", 0, 0, 0.5, 0.5, 0.9),
            gt_inst(2, "desk", "Table", 2, 0, 1.2, 0.7, 0.75),
            gt_inst(3, "bathtub", None, 4, 0, 1.7, 0.75, 0.6, npk=True),
            gt_inst(4, "vase", None, 6, 0, 0.2, 0.2, 0.3),
        ]}
        dets = sitemap([item(1, "DiningChair", 0.8, 0, 0, 0.5, 0.5, 0.9), item(2, "Table", 0.7, 2, 0, 1.2, 0.7, 0.75),
                        item(3, "Sink", 0.5, 4, 0, 1.7, 0.75, 0.6), item(4, "Plant", 0.4, 6, 0, 0.2, 0.2, 0.3)])
        r = so.score([("a", gt, dets)])
        self.assertEqual(r["kinds"]["chair"]["@0.25"]["tp"], 1)
        self.assertEqual(r["kinds"]["Table"]["@0.25"]["tp"], 1)
        # A sink box on a bathtub is a false positive sink; a plant box on a vase has no truth at all.
        self.assertEqual((r["kinds"]["Sink"]["@0.25"]["tp"], r["kinds"]["Sink"]["@0.25"]["precision"]), (0, 0.0))
        self.assertIsNone(r["kinds"]["Sink"]["@0.25"]["recall"])
        self.assertEqual(r["confusion@0.25"][so.NO_KIND], {"Sink": 1})
        self.assertEqual(r["confusion@0.25"]["chair"], {"DiningChair": 1})
        self.assertEqual(r["truths"]["a"], 3)

    def test_iou_half_threshold_and_the_gate(self):
        # Five beds; boxes shifted so IoU lies between 0.25 and 0.5 for all of them.
        gts = {"instances": [gt_inst(i, "bed", "Bed", 10 * i, 0, 2.0, 1.0, 0.6) for i in range(5)]}
        dets = sitemap([item(i, "Bed", 0.5, 10 * i + 0.8, 0, 2.0, 1.0, 0.6) for i in range(5)])
        r = so.score([("a", gts, dets)])
        self.assertEqual(r["kinds"]["Bed"]["@0.25"]["tp"], 5)
        self.assertEqual(r["kinds"]["Bed"]["@0.5"]["tp"], 0)
        self.assertTrue(r["gate"]["Bed"]["gated"] and r["gate"]["Bed"]["pass"])

    def test_baseline_boxes_and_the_compare_rule(self):
        gt = {"instances": [gt_inst(1, "indoor-plant", "Plant", 0, 0, 0.4, 0.4, 1.0)]}
        base = {"format": "vigil-recon-boxes/1", "boxes": [{"kind": "Plant", "score": 0.9, "box": gt["instances"][0]["box"]}]}
        with tempfile.TemporaryDirectory() as t:
            t = Path(t)
            (t / "gt.json").write_text(json.dumps(gt))
            (t / "ours.json").write_text(json.dumps(sitemap([])))
            (t / "base.json").write_text(json.dumps(base))
            so.main(["--scene", "a", str(t / "gt.json"), str(t / "ours.json"), "--baseline", "a", str(t / "gt.json"), str(t / "base.json"), "--out", str(t / "s.json")])
            s = json.loads((t / "s.json").read_text())
        self.assertEqual(s["compare"]["Plant"]["baseline_minus_ours"], 1.0)
        self.assertTrue(s["compare"]["recommend_appearance_detector"])
        self.assertTrue(s["internal"])
        with self.assertRaises(ValueError):
            so.detections_of({"format": "nope"})

    def test_templates_score_both_systems_on_the_same_scans(self):
        gt = {"instances": [gt_inst(1, "toilet", "Toilet", 0, 0, 0.7, 0.4, 0.8)]}
        with tempfile.TemporaryDirectory() as t:
            t = Path(t)
            for s in ("1", "2", "3", "4"):
                (t / s).mkdir()
                (t / s / "gt.json").write_text(json.dumps({**gt, "left_out": "pose check" if s == "4" else None}))
                if s != "2":
                    (t / s / "ours.json").write_text(json.dumps(sitemap([item(1, "Toilet", 0.9, 0, 0, 0.7, 0.4, 0.8)])))
                if s != "3":
                    (t / s / "base.json").write_text(json.dumps({"format": "vigil-recon-boxes/1", "boxes": []}))
            (t / "scans.txt").write_text("1\n2\n3\n4\n")
            so.main(["--scans-file", str(t / "scans.txt"), "--gt-template", str(t / "{scan}" / "gt.json"),
                     "--ours-template", str(t / "{scan}" / "ours.json"), "--baseline-template", str(t / "{scan}" / "base.json"),
                     "--out", str(t / "s.json"), "--note", "bin=vigil_recon_eval", "--note", "bin_sha256=abc"])
            s = json.loads((t / "s.json").read_text())
        self.assertEqual(s["provenance"], {"bin": "vigil_recon_eval", "bin_sha256": "abc"})
        self.assertEqual(s["ours"]["scenes"], ["1"])
        self.assertEqual(s["baseline"]["scenes"], ["1"])
        self.assertEqual(s["left_out"], {"ground_truth": {"4": "pose check"}, "no_output": {"2": ["ours"], "3": ["baseline"]}})


if __name__ == "__main__":
    unittest.main()
