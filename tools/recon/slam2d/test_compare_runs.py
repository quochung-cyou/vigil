"""Self-test of compare_runs.py on hand-made run reports (no dataset).

    python -I tools/recon/slam2d/test_compare_runs.py
"""

import json
import os
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import compare_runs as C  # noqa: E402


def write_run(d, name, extent, tum, closures, edges, keyframes=10):
    os.makedirs(d, exist_ok=True)
    with open(os.path.join(d, f"{name}.tum"), "w") as f:
        f.write(tum)
    report = {"name": name, "config": {"map_half_extent_m": extent, "map_res_m": 0.04}, "config_changed_from_default": {"map_half_extent_m": {"used": extent}},
              "log": {"laser_in_base_min_max": {"x": [-0.04, -0.04], "y": [0.0, 0.0], "th": [0.0, 0.0]}},
              "trajectory": {"file": f"{name}.tum"}, "runtime": {"thread_cpu_s": extent / 10}, "occupancy_bounds": {"touches_edge": extent < 50},
              "keyframes": keyframes, "loop_closures": closures, "loop_edges": edges}
    path = os.path.join(d, f"{name}.json")
    with open(path, "w") as f:
        json.dump(report, f)
    return path


class Compare(unittest.TestCase):
    def test_identical_results_at_two_extents(self):
        with tempfile.TemporaryDirectory() as d:
            closures = [{"from_kf": 40, "to_kf": 3, "quality": 0.7}]
            edges = [{"i": 3, "j": 40, "z": [1.0, 0.0, 0.1]}]
            a = write_run(os.path.join(d, "a"), "aces", 300.0, "1.0 0 0 0 0 0 0 1\n", closures, edges)
            b = write_run(os.path.join(d, "b"), "aces", 40.0, "1.0 0 0 0 0 0 0 1\n", closures, edges)
            r = C.compare(a, b)
            self.assertTrue(r["identical"])
            self.assertEqual(r["other_differing_fields"], [])  # runtime, extent, bounds are run-only
            self.assertEqual((r["a"]["map_half_extent_m"], r["b"]["map_half_extent_m"]), (300.0, 40.0))
            self.assertEqual(C.main([a, b, "--out", os.path.join(d, "c.json")]), 0)

    def test_any_difference_is_found(self):
        with tempfile.TemporaryDirectory() as d:
            e = [{"i": 3, "j": 40, "z": [1.0, 0.0, 0.1]}]
            a = write_run(os.path.join(d, "a"), "aces", 300.0, "1.0 0 0 0 0 0 0 1\n", [], e)
            b = write_run(os.path.join(d, "b"), "aces", 40.0, "1.0 0 0 0 0 0 0.000001 1\n", [], e)
            self.assertFalse(C.compare(a, b)["trajectory_identical"])
            c = write_run(os.path.join(d, "c"), "aces", 40.0, "1.0 0 0 0 0 0 0 1\n", [], [{"i": 3, "j": 41, "z": [1.0, 0.0, 0.1]}], keyframes=11)
            r = C.compare(a, c)
            self.assertTrue(r["trajectory_identical"] and not r["loop_edges_identical"] and not r["identical"])
            self.assertEqual(r["other_differing_fields"], ["keyframes"])
            self.assertEqual(C.main([a, c]), 1)


class Extent(unittest.TestCase):
    def test_the_extents_that_hold_a_run(self):
        with tempfile.TemporaryDirectory() as d:
            tum = "1.0 0 0 0 0 0 0 1\n2.0 3.01 -5.0 0 0 0 0 1\n3.0 -1.0 2.0 0 0 0 0 1\n"
            e = C.extents(write_run(d, "aces", 300.0, tum, [], []))
            self.assertEqual(e["trajectory_reach_m"], 5.0)
            # 5.0 m is exactly 125 cells of 4 cm: 126 cells hold it.
            self.assertAlmostEqual(e["holds_trajectory_m"], 126 * 0.04)
            # 5.0 + 8 m range + 0.04 m mount = 13.04 m = 326 cells: 327.
            self.assertAlmostEqual(e["holds_every_ray_end_m"], 327 * 0.04)
            self.assertEqual((e["run_half_extent_m"], e["touches_edge"]), (300.0, False))


if __name__ == "__main__":
    unittest.main()
