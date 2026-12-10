"""Self-test of t1_verdict.py on hand-made scores (no dataset).

    python -I tools/recon/slam2d/test_t1_verdict.py
"""

import json
import os
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import t1_verdict as V  # noqa: E402


def write_scores(run, name, means, scores_dir="scores"):
    os.makedirs(os.path.join(run, scores_dir), exist_ok=True)
    for s, m in means.items():
        stat = {"mean": m, "std": m / 2}
        with open(os.path.join(run, scores_dir, f"{name}.{s}.json"), "w") as f:
            json.dump({"relations": 10, "scored": 10, "endpoints": {}, "translational_m": stat, "rotational_deg": stat,
                       "translational_sq_m2": stat, "rotational_sq_deg2": stat}, f)


class Rule(unittest.TestCase):
    def test_the_two_conditions(self):
        self.assertTrue(V.verdict({"product": 0.15, "cartographer": 0.10, "slam_toolbox": 0.15})["pass"])  # 1.5 x exactly, equal
        v = V.verdict({"product": 0.16, "cartographer": 0.10, "slam_toolbox": 0.20})
        self.assertEqual((v["product_vs_1.5x_cartographer"], v["product_vs_slam_toolbox"], v["pass"]), (False, True, False))
        v = V.verdict({"product": 0.05, "cartographer": 0.10, "slam_toolbox": 0.04})
        self.assertEqual((v["product_vs_1.5x_cartographer"], v["product_vs_slam_toolbox"], v["pass"]), (True, False, False))

    def test_every_log_must_pass(self):
        with tempfile.TemporaryDirectory() as run:
            write_scores(run, "a", {"product": 0.05, "cartographer": 0.05, "slam_toolbox": 0.06})
            write_scores(run, "b", {"product": 0.20, "cartographer": 0.05, "slam_toolbox": 0.30})
            t = V.table(run, ["a", "b"])
            self.assertEqual([l["verdict"]["pass"] for l in t["logs"]], [True, False])
            self.assertFalse(t["pass"])
            md = V.markdown(t)
            self.assertIn("| a | product | 0.0500 ± 0.0250 |", md)
            self.assertIn("T1: FAIL", md)
            # Reference and sensitivity rows are shown, labelled, and decide nothing.
            write_scores(run, "a", {"odometry": 9.0, "cartographer-odom": 0.01})
            t = V.table(run, ["a"])
            self.assertTrue(t["pass"])
            md = V.markdown(t)
            self.assertIn("| a | odometry (ungated) | 9.0000", md)
            self.assertIn("| a | cartographer-odom (ungated) | 0.0100", md)
            # A product with no trajectory fails its log.
            os.rename(os.path.join(run, "scores", "b.product.json"), os.path.join(run, "b.product.moved"))
            t = V.table(run, ["b"])
            self.assertEqual(t["logs"][0]["verdict"], {"pass": False, "missing": ["product"]})
            self.assertIn("| b | product | no trajectory |", V.markdown(t))
            self.assertEqual(V.main(["--run", run, "--names", "a", "--out", os.path.join(run, "t.json")]), 0)
            with open(os.path.join(run, "t.json")) as f:
                self.assertTrue(json.load(f)["pass"])

    def test_another_scores_directory_is_read_on_its_own(self):
        with tempfile.TemporaryDirectory() as run:
            write_scores(run, "c", {"product": 0.05, "cartographer": 0.05, "slam_toolbox": 0.06})
            write_scores(run, "c", {"product": 0.50, "cartographer": 0.05, "slam_toolbox": 0.06}, "scores-global")
            self.assertTrue(V.table(run, ["c"])["pass"])
            t = V.table(run, ["c"], "scores-global", "held-out, global relations (ungated)")
            self.assertFalse(t["pass"])
            self.assertEqual(t["scores_dir"], "scores-global")
            self.assertTrue(V.markdown(t).startswith("held-out, global relations (ungated) (scores: scores-global)\n"))
            self.assertEqual(V.main(["--run", run, "--names", "c", "--scores-dir", "scores-global", "--out", os.path.join(run, "g.json")]), 0)
            with open(os.path.join(run, "g.json")) as f:
                self.assertEqual(json.load(f)["logs"][0]["rows"]["product"]["translational_m"]["mean"], 0.50)

    def test_an_ungated_table_decides_nothing_and_says_so(self):
        with tempfile.TemporaryDirectory() as run:
            write_scores(run, "c", {"product": 43.17, "cartographer": 147.93, "slam_toolbox": 84.66}, "scores-global")
            gated = V.table(run, ["c"], "scores-global")
            self.assertTrue(gated["pass"])
            t = V.table(run, ["c"], "scores-global", "held-out, scores-global (ungated)", ungated=True)
            self.assertNotIn("pass", t)
            self.assertTrue(t["would_pass"])
            self.assertEqual(t["logs"][0]["verdict"]["would_pass"], True)
            self.assertNotIn("pass", t["logs"][0]["verdict"])
            md = V.markdown(t)
            self.assertNotIn("T1: PASS", md)
            self.assertIn("\nT1 rule applied for reference only (ungated, decides nothing): would pass (", md)
            self.assertNotIn("| pass |", md)  # no row mark
            self.assertIn("| c | product | 43.1700 ± 21.5850 |", md)
            write_scores(run, "c", {"product": 500.0}, "scores-global")
            self.assertIn(": would fail (", V.markdown(V.table(run, ["c"], "scores-global", ungated=True)))
            out = os.path.join(run, "u.json")
            self.assertEqual(V.main(["--run", run, "--names", "c", "--scores-dir", "scores-global", "--ungated", "--out", out]), 0)
            with open(out) as f:
                self.assertFalse(json.load(f)["would_pass"])
            # Without the flag the gated form is unchanged.
            self.assertIn("\nT1: FAIL (", V.markdown(V.table(run, ["c"], "scores-global")))

    def test_run_facts_as_recorded(self):
        with tempfile.TemporaryDirectory() as run:
            write_scores(run, "c", {"product": 0.05, "cartographer": 0.05, "slam_toolbox": 0.06})
            os.makedirs(os.path.join(run, "product"))
            os.makedirs(os.path.join(run, "slam_toolbox"))
            with open(os.path.join(run, "product", "c.json"), "w") as f:
                json.dump({"log": {"counts": {"ROBOTLASER1": 6917, "ODOM": 7000}, "laser_tag": "ROBOTLASER1"}, "scans": 6917,
                           "occupancy_bounds": {"touches_edge": False}, "config": {"map_half_extent_m": 300.0},
                           "input": {"scan_timing": "instant"}, "runtime": {"thread_cpu_s": 10.0, "with_finish_wall_s": 12.0}}, f)
            with open(os.path.join(run, "slam_toolbox", "c.slam_toolbox.json"), "w") as f:
                json.dump({"scans_in_graph": 2000, "beam_count_rejections": 1748, "node_cpu_s": 5.0, "play_wall_s": 70.0}, f)
            t = V.table(run, ["c"])
            p = t["logs"][0]["rows"]["product"]["run_facts"]
            self.assertEqual((p["scans_dropped"], p["touches_edge"], p["map_half_extent_m"], p["scan_timing"]), (0, False, 300.0, "instant"))
            self.assertEqual(t["logs"][0]["rows"]["slam_toolbox"]["run_facts"], {"scans_in_graph": 2000, "beam_count_rejections": 1748})
            md = V.markdown(t)
            self.assertIn("| 0 dropped of 6917; edge no | pass |", md)
            self.assertIn("| 2000 in graph; 1748 beam-count refusals |", md)
            # A run made before the count existed says so instead of a zero.
            self.assertEqual(V.facts_cell({"scans_in_graph": 5}), "5 in graph; ? beam-count refusals")

    def test_the_product_beside_another_runs_baselines(self):
        with tempfile.TemporaryDirectory() as root:
            t1, seen = os.path.join(root, "t1"), os.path.join(root, "seen")
            write_scores(t1, "a", {"product": 0.9, "cartographer": 0.10, "slam_toolbox": 0.08, "odometry": 3.0})
            write_scores(seen, "a", {"product": 0.07, "product-c1": 0.5})
            t = V.table(seen, ["a"], label="seen", baselines_run=t1)
            rows = t["logs"][0]["rows"]
            self.assertEqual({s: r["translational_m"]["mean"] for s, r in rows.items() if r},
                             {"product": 0.07, "product-c1": 0.5, "cartographer": 0.10, "slam_toolbox": 0.08, "odometry": 3.0})
            self.assertTrue(t["pass"])
            self.assertIn(f"every row but the product's from {t1}", V.markdown(t))
            # Without it, the seen run alone has no baselines: the log cannot pass.
            self.assertEqual(V.table(seen, ["a"])["logs"][0]["verdict"]["missing"], ["cartographer", "slam_toolbox"])


if __name__ == "__main__":
    unittest.main()
