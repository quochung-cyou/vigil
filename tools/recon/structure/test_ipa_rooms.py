"""Tests of the PGM module, the ipa map list and the port of ipa's computePrecisionRecall."""
from __future__ import annotations

import json
import math
import tempfile
import unittest
from pathlib import Path

import numpy as np
from scipy import ndimage

import ipa_maps
import ipa_rooms
import pnm


class Pgm(unittest.TestCase):
    def test_round_trips_8_and_16_bit(self):
        a8 = np.arange(12, dtype=np.uint8).reshape(3, 4)
        a16 = np.array([[0, 1, 258], [65535, 7, 300]], dtype=np.uint16)
        self.assertTrue(np.array_equal(pnm.decode(pnm.encode(a8)), a8))
        b = pnm.decode(pnm.encode(a16))
        self.assertEqual(b.dtype, np.uint16)
        self.assertTrue(np.array_equal(b, a16))
        # Most significant byte first (Netpbm).
        self.assertEqual(pnm.encode(np.array([[258]], dtype=np.uint16))[-2:], b"\x01\x02")

    def test_reads_comments_and_refuses_bad_files(self):
        self.assertEqual(pnm.decode(b"P5\n# a comment\n2 1\n255\n\x05\x06").tolist(), [[5, 6]])
        for bad in (b"P2\n1 1\n255\n\x00", b"P5\n2 2\n255\n\x00", b"P5\n1 1\n255", b"P5\n1 1\n0\n\x00"):
            with self.assertRaises(ValueError):
                pnm.decode(bad)
        with self.assertRaises(ValueError):
            pnm.encode(np.array([[70000]]))


class Maps(unittest.TestCase):
    def test_the_evaluations_forty_maps(self):
        self.assertEqual(len(ipa_maps.MAPS), 40)
        self.assertEqual(len(set(ipa_maps.MAPS)), 40)
        self.assertEqual(ipa_maps.plan_of("NLB_furnitures"), "NLB")
        self.assertEqual(ipa_maps.binarize(np.array([[249, 250]])).tolist(), [[0, 255]])


def two_rooms_gt() -> np.ndarray:
    """Two 20x20 white rooms split by a black column, on black."""
    gt = np.zeros((22, 43), dtype=np.uint8)
    gt[1:21, 1:21] = 255
    gt[1:21, 22:42] = 255
    return gt


class PrecisionRecall(unittest.TestCase):
    def test_the_hand_computed_case_of_pr_check(self):
        # The same case as ipa/pr_check.cpp --self-test.
        seg = np.zeros((22, 43), dtype=np.int32)
        seg[1:21, 1:32] = 1  # 400 left + 20 line + 200 right
        seg[1:21, 32:42] = 2  # 200 right
        r = ipa_rooms.score_map(ipa_rooms.gt_room_ids(two_rooms_gt()), seg)
        self.assertAlmostEqual(r["precision_micro"], (400 / 620 + 1.0) / 2, places=12)
        self.assertAlmostEqual(r["precision_macro"], 600 / 820, places=12)
        self.assertAlmostEqual(r["recall_micro"], 0.75, places=12)
        self.assertAlmostEqual(r["recall_macro"], 600 / 800, places=12)
        self.assertEqual((r["segments"], r["gt_rooms"]), (2, 2))

    def test_threshold_connectivity_and_small_rooms(self):
        gt = two_rooms_gt()
        # 250 is not white (> 250), so a 250 line splits a room like black.
        gt[10, 1:21] = 250
        ids = ipa_rooms.gt_room_ids(gt)
        self.assertEqual(int(ids.max()) + 1, 3)
        # A diagonal touch joins two regions (8-connectivity).
        g = np.zeros((30, 30), dtype=np.uint8)
        g[0:12, 0:12] = 255
        g[12:24, 12:24] = 255
        self.assertEqual(int(ipa_rooms.gt_room_ids(g).max()) + 1, 1)
        # A room of exactly 100 pixels is dropped, 101 kept.
        g = np.zeros((40, 40), dtype=np.uint8)
        g[0:10, 0:10] = 255
        g[20:30, 20:30] = 255
        g[20, 30] = 255
        ids = ipa_rooms.gt_room_ids(g)
        self.assertEqual(int(ids.max()) + 1, 1)
        self.assertEqual(int((ids == 0).sum()), 101)

    def test_segments_group_by_label_not_connectivity(self):
        seg = np.zeros((22, 43), dtype=np.int32)
        seg[1:21, 1:11] = 5  # 200 px in the left room
        seg[1:21, 32:42] = 5  # the same label in the right room
        seg[1:3, 22:30] = 9  # 16 px: dropped (<= 100)
        segs = ipa_rooms.label_segments(seg)
        self.assertEqual([len(s) for s in segs], [400])
        r = ipa_rooms.precision_recall(ipa_rooms.gt_room_ids(two_rooms_gt()), segs)
        self.assertAlmostEqual(r["precision_micro"], 0.5)
        # Each true room's best overlap is the one segment's 200 of its 400 pixels.
        self.assertAlmostEqual(r["recall_micro"], 0.5)
        self.assertAlmostEqual(r["recall_macro"], 400 / 800)

    def test_nothing_segmented_is_ipas_zero_over_zero(self):
        r = ipa_rooms.score_map(ipa_rooms.gt_room_ids(two_rooms_gt()), np.zeros((22, 43), dtype=np.int32))
        self.assertTrue(math.isnan(r["precision_micro"]) and math.isnan(r["precision_macro"]))
        self.assertEqual((r["recall_micro"], r["recall_macro"]), (0.0, 0.0))

    def test_overlapping_rectangles_score_as_sets(self):
        gt_ids = ipa_rooms.gt_room_ids(two_rooms_gt())
        # Image coordinates: the left room's pixels span [1, 21) x [1, 21).
        left = ipa_rooms.polygon_pixels([[1, 1], [21, 1], [21, 21], [1, 21]], gt_ids.shape)
        self.assertEqual(len(left), 400)
        both = ipa_rooms.polygon_pixels([[1, 1], [42, 1], [42, 21], [1, 21]], gt_ids.shape)
        r = ipa_rooms.precision_recall(gt_ids, [left, both])
        self.assertAlmostEqual(r["recall_micro"], 1.0)
        self.assertAlmostEqual(r["precision_micro"], (1.0 + 400 / 820) / 2)
        # A turned square: pixel centres inside a diamond.
        d = ipa_rooms.polygon_pixels([[10, 0], [20, 10], [10, 20], [0, 10]], (22, 43))
        self.assertTrue(180 <= len(d) <= 220)

    def test_means_count_nan_as_zero_and_name_it(self):
        rows = {"a": {k: 1.0 for k in ipa_rooms.KEYS}, "b": {k: math.nan for k in ipa_rooms.KEYS}}
        m = ipa_rooms.means(rows, ["a", "b"])
        self.assertEqual(m["precision_macro"], 0.5)
        self.assertEqual(m["nan_maps"], ["b"])

    def test_gate_compares_with_morphological_minus_a_tenth(self):
        ones = {n: {k: 0.9 for k in ipa_rooms.KEYS} for n in ipa_maps.MAPS}
        lower = {n: {k: 0.79 for k in ipa_rooms.KEYS} for n in ipa_maps.MAPS}
        readings = ("primary (ipa *_macro)", "secondary (ipa *_micro)")
        g = ipa_rooms.gate({"sets": {"ours": lower, "morphological": ones}})
        self.assertFalse(any(g[r]["pass"] for r in readings))
        self.assertEqual(g["maps"], 40)
        self.assertAlmostEqual(g[readings[0]]["bar"][0], 0.8)
        just = {n: {k: 0.8 for k in ipa_rooms.KEYS} for n in ipa_maps.MAPS}
        g = ipa_rooms.gate({"sets": {"ours": just, "morphological": ones}})
        self.assertTrue(all(g[r]["pass"] for r in readings))
        # Another set: the means are over its own maps, whatever ipa's 40 hold.
        other = {"maps": ["p1", "p2"], "sets": {"new": {"p1": {k: 0.9 for k in ipa_rooms.KEYS}, "p2": {k: 0.5 for k in ipa_rooms.KEYS}},
                                                "morphological": {"p1": {k: 0.75 for k in ipa_rooms.KEYS}, "p2": {k: 0.75 for k in ipa_rooms.KEYS}}}}
        g = ipa_rooms.gate(other, "new")
        self.assertEqual(g["maps"], 2)
        self.assertAlmostEqual(g[readings[0]]["new"][0], 0.7)
        self.assertTrue(g[readings[0]]["pass"])

    def test_amendment_7_selection(self):
        def row(p, r):
            return {"precision_macro": p, "recall_macro": r, "precision_micro": p, "recall_micro": r}

        scores = {"maps": ["a", "b"], "sets": {
            "morphological": {"a": row(0.6, 0.9), "b": row(0.6, 0.9)},  # objective 0.75
            "distance": {"a": row(0.7, 0.8), "b": row(0.62, 0.9)},  # 0.755: within 0.01
            "voronoi": {"a": row(0.9, 0.9), "b": None}}}  # b failed: 0.45
        s = ipa_rooms.select(scores, ["morphological", "distance", "voronoi"])
        self.assertEqual(s["best"], "distance")
        self.assertEqual(s["decision"], "morphological")
        self.assertAlmostEqual(s["methods"]["distance"]["objective"], 0.755)
        self.assertEqual(s["methods"]["voronoi"]["failed_plans"], ["b"])
        scores["sets"]["distance"]["a"] = row(0.8, 0.9)  # 0.80: beats morphological by 0.05
        self.assertEqual(ipa_rooms.select(scores, ["morphological", "distance", "voronoi"])["decision"], "distance")

    def test_the_bins_command_line(self):
        import argparse

        a = argparse.Namespace(bin="/b/vigil_recon_rooms", decoded="/d", out="/o", res=0.05, occupied_max=89, max_wall_m=0.0,
                               bin_arg=[["--room-upper-m2", "47"], ["--room-lower-m2", "0.8"]])
        cmd = ipa_rooms.bin_command(a, "colorful_1")
        self.assertEqual(cmd[:3], ["/b/vigil_recon_rooms", "--map", "/d/colorful_1.pgm"])
        self.assertEqual(cmd[-4:], ["--room-upper-m2", "47", "--room-lower-m2", "0.8"])
        self.assertNotIn("--max-wall-m", cmd)
        self.assertEqual(cmd[cmd.index("--occupied-max") + 1], "89")
        a.bin_arg, a.max_wall_m = [], 0.6
        self.assertEqual(ipa_rooms.bin_command(a, "x")[-2:], ["--max-wall-m", "0.6"])
        # Amendment 9's origin goes to the bin as --origin U,V, the map path unchanged.
        a.max_wall_m = 0.0
        cmd = ipa_rooms.bin_command(a, "x", None, (12, 7))
        self.assertEqual(cmd[-2:], ["--origin", "12,7"])
        self.assertEqual(cmd[cmd.index("--map") + 1], "/d/x.pgm")
        self.assertNotIn("--origin", ipa_rooms.bin_command(a, "x"))

    def test_amendment_9_origin_rule(self):
        # A 40 x 60 map: a doorless walled box at the centre (16 free px), the main floor on the left
        # (544 free px), a 6 px free strip, and one free pixel touching the strip only diagonally
        # (its own 4-connected region); unknown elsewhere.
        g = np.full((40, 60), ipa_rooms.UNKNOWN_GREY, np.uint8)
        g[17:23, 27:33] = 0
        g[18:22, 28:32] = 255  # the enclosed box, around the image centre (30, 20)
        g[2:38, 2:20] = 0
        g[3:37, 3:19] = 255  # the main floor
        g[0:2, 20:23] = 255  # the strip, columns 20-22, rows 0-1
        g[2, 23] = 255  # diagonal to the strip's corner (22, 1)
        grey = g.copy()
        lab, n = ndimage.label(grey >= 250, structure=ipa_rooms.FOUR)
        self.assertEqual(n, 4)  # box, floor, strip, the diagonal pixel: 4-connectivity
        sh = ipa_rooms.reach_shares(grey)
        total = int((grey >= 250).sum())
        self.assertEqual(total, 16 + 544 + 6 + 1)
        self.assertEqual(sh["free_px"], total)
        o = sh["s1_origin"]
        self.assertTrue(18 <= o[1] < 22 and 28 <= o[0] < 32)  # S1's origin is inside the box
        self.assertAlmostEqual(sh["s1_reachable_share"], 16 / total)
        self.assertAlmostEqual(sh["largest_region_share"], 544 / total)
        self.assertFalse(sh["s1_origin_in_largest"])
        m = ipa_rooms.largest_region_input(grey)
        # Only free pixels outside the largest region change, and they become unknown.
        changed = m != grey
        self.assertTrue(np.all(grey[changed] >= 250) and np.all(m[changed] == ipa_rooms.UNKNOWN_GREY))
        self.assertTrue(np.array_equal(m <= ipa_maps.OCCUPIED_MAX, grey <= ipa_maps.OCCUPIED_MAX))  # the keyframe points
        self.assertEqual(int(changed.sum()), total - 544)
        # The bin's own pick on the masked input (the nearest free pixel) is the amended origin:
        # the nearest free pixel within the largest region, found here by brute force.
        new = ipa_rooms.s1_origin(m)
        self.assertEqual(new, sh["amended_origin"])
        vv, uu = np.nonzero(ipa_rooms.largest_region_mask(grey))
        d = (uu + 0.5 - 30) ** 2 + (vv + 0.5 - 20) ** 2
        self.assertEqual(new, (int(uu[np.argmin(d)]), int(vv[np.argmin(d)])))
        # The free floor reachable (4-connected) from that origin is the same with and without the
        # masking: what the step's reach from its origin sees.
        def reach(img):
            lab, _ = ndimage.label(img >= 250, structure=ipa_rooms.FOUR)
            return lab == lab[new[1], new[0]]

        self.assertTrue(np.array_equal(reach(grey), reach(m)))
        # A plan whose S1 origin is already in the largest region is unchanged by the rule's origin.
        g2 = np.full((20, 20), 255, np.uint8)
        g2[0, 0] = 0
        self.assertEqual(ipa_rooms.reach_shares(g2)["amended_origin"], ipa_rooms.s1_origin(g2))
        self.assertTrue(ipa_rooms.reach_shares(g2)["s1_origin_in_largest"])

    def test_dock_origin_and_gt_check(self):
        g = np.full((22, 43), 0, np.uint8)
        g[1:21, 1:21] = 255
        g[1:21, 22:42] = 255
        g[5, 30] = 160
        with tempfile.TemporaryDirectory() as t:
            p = Path(t) / "dock.json"
            p.write_text(json.dumps({"originPixel": [3, 4], "state": "Free", "startPixel": [5, 6]}))
            d = ipa_rooms.dock_origin(p, g)
            self.assertEqual((d["start_pixel"], d["origin_pixel"]), ((5, 6), [3, 4]))
            self.assertAlmostEqual(d["dock_reachable_share"], 400 / 799)  # the left room of 799 free px
            p.write_text(json.dumps({"startPixel": [21, 6]}))  # the dividing wall
            with self.assertRaises(SystemExit):
                ipa_rooms.dock_origin(p, g)
        gt = two_rooms_gt()
        c = ipa_rooms.gt_check(gt, g)
        self.assertTrue(c["ok"] and c["same_size"] and c["border_black"])
        self.assertEqual((c["levels"], c["rooms_over_100_px"]), ([0, 255], 2))
        self.assertAlmostEqual(c["white_not_free_share"], 1 / 800)  # the one unknown pixel under a room
        self.assertAlmostEqual(c["white_unknown_share"], 1 / 800)
        self.assertEqual((c["white_occupied_share"], c["white_regions"], c["room_px"]), (0.0, 2, [400, 400]))
        g2 = g.copy()
        g2[1:3, 1:21] = 0  # an occupied band across the left room
        self.assertAlmostEqual(ipa_rooms.gt_check(gt, g2)["white_occupied_share"], 40 / 800)
        bad = gt.copy()
        bad[0, 0] = 255  # the border not black
        self.assertFalse(ipa_rooms.gt_check(bad, g)["ok"])
        labels = gt.copy()
        labels[1:21, 22:42] = 2  # a label image, not ipa's form
        self.assertFalse(ipa_rooms.gt_check(labels, g)["ok"])
        self.assertFalse(ipa_rooms.gt_check(gt[:, :40], g)["ok"])

    def test_same_labels(self):
        with tempfile.TemporaryDirectory() as t:
            a, b = Path(t) / "a", Path(t) / "b"
            a.mkdir()
            b.mkdir()
            for n, (x, y) in {"p": (1, 1), "q": (1, 2)}.items():
                pnm.write(a / f"{n}.pgm", np.array([[x]], np.uint16))
                pnm.write(b / f"{n}.pgm", np.array([[y]], np.uint16))
            pnm.write(a / "r.pgm", np.array([[1]], np.uint16))
            self.assertEqual(ipa_rooms.same_labels(a, b, ["p", "q", "r"]), {"maps": 3, "identical": 1, "differ": ["q"], "missing": ["r"]})

    def test_names_files(self):
        with tempfile.TemporaryDirectory() as t:
            p = Path(t) / "names.txt"
            p.write_text("colorful_11260\nhigh_quality_19\n")
            self.assertEqual(ipa_maps.names(str(p)), ["colorful_11260", "high_quality_19"])
            self.assertEqual(ipa_maps.plans_of(ipa_maps.names(str(p))), ["colorful_11260", "high_quality_19"])
            p.write_text("a\na\n")
            with self.assertRaises(ValueError):
                ipa_maps.names(str(p))
        self.assertEqual(ipa_maps.names(""), ipa_maps.MAPS)

    def test_score_and_official_agreement_files(self):
        with tempfile.TemporaryDirectory() as t:
            t = Path(t)
            dec, lab = t / "decoded", t / "labels"
            dec.mkdir()
            lab.mkdir()
            for p in ipa_maps.PLANS:
                pnm.write(dec / f"{p}_gt.pgm", two_rooms_gt())
            seg = np.zeros((22, 43), dtype=np.uint16)
            seg[1:21, 1:21] = 1
            seg[1:21, 22:42] = 2
            pnm.write(lab / "lab_ipa.pgm", seg)
            ipa_rooms.main(["score", "--decoded", str(dec), "--set", f"x={lab}", "--out", str(t / "s.json")])
            s = json.loads((t / "s.json").read_text())
            self.assertEqual(s["sets"]["x"]["lab_ipa"]["precision_macro"], 1.0)
            self.assertIsNone(s["sets"]["x"]["office_a"])
            (t / "o.jsonl").write_text(json.dumps({"map": "lab_ipa", "official": {k: 1.0 for k in ipa_rooms.KEYS}}) + "\n")
            self.assertEqual(ipa_rooms.official_agreement(s, "x", t / "o.jsonl"), {"maps": 1, "max_abs_diff": 0.0})
            # Another set, by a names file: its own maps and ground truths only.
            pnm.write(dec / "colorful_1_gt.pgm", two_rooms_gt())
            pnm.write(lab / "colorful_1.pgm", seg)
            (t / "names.txt").write_text("colorful_1\n")
            ipa_rooms.main(["score", "--names-file", str(t / "names.txt"), "--decoded", str(dec), "--set", f"x={lab}",
                            "--set", f"morphological={lab}", "--out", str(t / "c.json")])
            c = json.loads((t / "c.json").read_text())
        self.assertEqual(c["maps"], ["colorful_1"])
        self.assertEqual(list(c["sets"]["x"]), ["colorful_1"])
        self.assertTrue(ipa_rooms.gate(c, "x")["primary (ipa *_macro)"]["pass"])


if __name__ == "__main__":
    unittest.main()
