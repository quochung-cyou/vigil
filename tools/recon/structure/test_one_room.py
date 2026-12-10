"""Tests of Amendment 4's ARKitScenes one-room check (one_room.py)."""
from __future__ import annotations

import argparse
import json
import math
import tempfile
import unittest
from pathlib import Path

import numpy as np

import ipa_rooms
import one_room
import pnm


def grid_of(rows_up: list[str], origin=(-1.0, -0.5), res=0.25) -> dict:
    """A sitemap OccupancyGrid from rows listed bottom (y = 0) first, one letter per cell."""
    flat = "".join(rows_up)
    runs, prev, n = [], flat[0], 0
    for c in flat:
        if c == prev:
            n += 1
        else:
            runs.append(f"{prev}{n}")
            prev, n = c, 1
    runs.append(f"{prev}{n}")
    return {"origin": list(origin), "res": res, "w": len(rows_up[0]), "h": len(rows_up), "cells": ",".join(runs)}


class Grid(unittest.TestCase):
    def test_decode_and_the_pgm_rows_run_down(self):
        g = grid_of(["fou", "uuf"])  # y = 0: f o u; y = 1: u u f
        self.assertEqual(one_room.decode_cells(g).tolist(), [["f", "o", "u"], ["u", "u", "f"]])
        # occupancy_pgm writes y = h - 1 first.
        self.assertEqual(one_room.grid_image(g).tolist(), [[160, 160, 255], [255, 0, 160]])
        with self.assertRaises(ValueError):
            one_room.decode_cells({**g, "cells": "f1,o1"})
        with self.assertRaises(ValueError):
            one_room.decode_cells({**g, "cells": "x6"})

    def test_the_start_pixel(self):
        # 6 x 3 cells of 0.25 m from (-1, -0.5).
        rows = ["uuuuuf", "uuffff", "uuuuuu"]
        g = grid_of(rows)
        r = one_room.start_record(g, [0.1, 0.3, 0.7, "turn"])
        # cell (4, 3): (0.3 + 0.5) / 0.25 = 3.2, outside the 3 rows. structure.rs then has no start,
        # though a free cell lies within 3 cells.
        self.assertEqual((r["originPixel"], r["startPixel"]), (None, None))
        r = one_room.start_record(g, [0.1, -0.2, 0.7])
        # cell (4, 1): free, so it is the start; image row h - 1 - 1 = 1.
        self.assertEqual((r["originPixel"], r["startPixel"], r["originCellState"], r["startIsOrigin"]), ([4, 1], [4, 1], "free", True))
        self.assertEqual(r["pose"], [0.1, -0.2, 0.7])
        r = one_room.start_record(g, [-0.9, -0.4, 0.0])
        # cell (0, 0) is unknown; ring d = 1 has no free cell, ring 2 first finds dx = 2, dy = 1: (2, 1).
        self.assertEqual((r["originPixel"], r["originCellState"], r["startPixel"], r["startIsOrigin"]), ([0, 2], "unknown", [2, 1], False))
        far = grid_of(["uuuuuf", "uuuuuu", "uuuuuu"])
        r = one_room.start_record(far, [-0.9, 0.2, 0.0])  # cell (0, 2); the free cell (5, 0) is 5 away
        self.assertIsNone(r["startPixel"])


class Score(unittest.TestCase):
    def test_free_floor_as_one_room(self):
        grey = np.full((22, 43), 160, np.uint8)
        grey[1:21, 1:21] = 255  # 400 free px
        grey[1:21, 22:42] = 255  # 400 free px, not connected: still the same one room
        one = np.zeros((22, 43), np.uint16)
        one[grey == 255] = 1
        r = one_room.score_scan(grey, one, 1)
        self.assertEqual((r["gt_rooms"], r["segments"], r["one_room"], r["free_px"]), (1, 1, True, 800))
        self.assertAlmostEqual(r["recall_macro"], 1.0)
        self.assertAlmostEqual(r["precision_macro"], 1.0)
        two = np.zeros((22, 43), np.uint16)
        two[1:21, 1:21] = 1
        two[1:21, 22:32] = 2  # 200 px; 200 free px left unlabelled
        r = one_room.score_scan(grey, two, 2)
        self.assertFalse(r["one_room"])
        self.assertAlmostEqual(r["recall_macro"], 400 / 800)  # the best segment's overlap
        self.assertAlmostEqual(r["precision_micro"], 1.0)
        unknown = one.copy()
        unknown[0, 0:5] = 1  # labelled pixels outside the free floor lower precision
        r = one_room.score_scan(grey, unknown, 1)
        self.assertAlmostEqual(r["precision_macro"], 800 / 805)

    def test_tally(self):
        t = one_room.tally({"a": 1, "b": 0, "c": 2, "d": 5, "e": 1})
        self.assertEqual(t["rooms_out"], {"0": 1, "1": 2, "2": 1, "3+": 1})
        self.assertAlmostEqual(t["exactly_one_room_share"], 0.4)
        self.assertEqual(t["not_one_room"], ["b", "c", "d"])


class EndToEnd(unittest.TestCase):
    def test_starts_and_score_files(self):
        with tempfile.TemporaryDirectory() as t:
            t = Path(t)
            rows = ["u" * 14] + ["u" + "f" * 12 + "u" for _ in range(12)] + ["u" * 14]  # 144 free px (ipa keeps > 100)
            g = grid_of(rows, origin=(-0.5, -0.5), res=0.1)
            for scan in ("s1", "s2", "s3"):
                run = t / scan / "robot" / "run"
                run.mkdir(parents=True)
                (run / "ours_sitemap.json").write_text(json.dumps({"occupancy": g}))
                pnm.write(run / "ours_occupancy.pgm", one_room.grid_image(g))
                (run / "ours_run.json").write_text(json.dumps({"rooms": 1}))
                (t / scan / "path.json").write_text(json.dumps({"poses": [[0.02, 0.02, 0.0, "turn"]]}))
            pnm.write(t / "s2" / "robot" / "run" / "ours_occupancy.pgm", np.zeros((14, 14), np.uint8))  # not the grid
            (t / "s3" / "path.json").write_text(json.dumps({"poses": [[5.0, 5.0, 0.0]]}))  # outside the map
            (t / "scans.txt").write_text("s1\ns2\ns3\n")
            args = ["--scans-file", str(t / "scans.txt"), "--run-template", str(t / "{scan}/robot/run")]
            paths = ["--path-template", str(t / "{scan}/path.json")]
            one_room.main(["starts", *args, *paths, "--res", "0.04", "--out", str(t / "starts-004")])
            self.assertEqual(json.loads((t / "starts-004" / "refused.json").read_text())["s1"], "the grid's resolution is 0.1 m, not 0.04 m")
            one_room.main(["starts", *args, *paths, "--res", "0.1", "--out", str(t / "starts")])
            self.assertEqual((t / "starts" / "names.txt").read_text(), "s1\n")
            refused = json.loads((t / "starts" / "refused.json").read_text())
            self.assertEqual(refused, {"s2": "ours_occupancy.pgm is not the sitemap's occupancy grid", "s3": "the robot's start lies outside the map"})
            rec = json.loads((t / "starts" / "s1.json").read_text())
            self.assertEqual((rec["startPixel"], rec["pgmIsSitemapGrid"]), ([5, 8], True))  # cell (5, 5), row 13 - 5
            # A room step's output as ipa_rooms.py ours writes it, read back by score.
            grey = pnm.read(t / "s1" / "robot" / "run" / "ours_occupancy.pgm")
            out = t / "ours"
            (out / "labels").mkdir(parents=True)
            (out / "json").mkdir()
            lab = np.where(grey == 255, 1, 0).astype(np.uint16)
            pnm.write(out / "labels" / "s1.pgm", lab)
            sha = ipa_rooms.sha256(t / "s1" / "robot" / "run" / "ours_occupancy.pgm")
            (out / "json" / "s1.json").write_text(json.dumps({"rooms": [{}], "sha256": sha}))
            (out / "runs.json").write_text(json.dumps({"bin_sha256": "b", "runs": {"s1": {"cmd": ["bin", "--origin", "5,8"]}}}))
            (t / "names.txt").write_text("s1\n")
            one_room.main(["score", "--scans-file", str(t / "names.txt"), "--run-template", str(t / "{scan}/robot/run"),
                           "--set", f"x={out}", "--out", str(t / "o.json")])
            o = json.loads((t / "o.json").read_text())
            self.assertEqual(o["summary"]["x"]["exactly_one_room_share"], 1.0)
            self.assertEqual(o["sets"]["x"]["s1"]["origin"], "5,8")
            self.assertEqual(o["product_run"]["rooms_out"]["1"], 1)
            self.assertAlmostEqual(o["summary"]["x"]["means"]["recall_macro"], 1.0)
            (out / "json" / "s1.json").write_text(json.dumps({"rooms": [{}], "sha256": "another map"}))
            with self.assertRaises(SystemExit):
                one_room.main(["score", "--scans-file", str(t / "names.txt"), "--run-template", str(t / "{scan}/robot/run"),
                               "--set", f"x={out}", "--out", str(t / "o.json")])

    def test_ours_reads_a_map_template_in_place(self):
        a = argparse.Namespace(bin="/b", decoded="", out="/o", res=0.04, occupied_max=89, max_wall_m=0.0, bin_arg=[])
        cmd = ipa_rooms.bin_command(a, "s1", Path("/runs/s1/robot/run/ours_occupancy.pgm"), (3, 4))
        self.assertEqual(cmd[cmd.index("--map") + 1], "/runs/s1/robot/run/ours_occupancy.pgm")
        self.assertEqual(cmd[-2:], ["--origin", "3,4"])
        self.assertTrue(math.isclose(float(cmd[cmd.index("--res") + 1]), 0.04))


if __name__ == "__main__":
    unittest.main()
