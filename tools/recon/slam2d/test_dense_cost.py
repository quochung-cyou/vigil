"""Self-test of dense_cost.py on runs made from a known cost model.

    python -I tools/recon/slam2d/test_dense_cost.py
"""

import json
import os
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import dense_cost as D  # noqa: E402

F, KAPPA, PHI = 0.03, 1.3e-9, 5e-9


def run(scans, N, from_kfs, extent=100.0):
    s3 = sum((3 * (k + 1)) ** 3 for k in from_kfs)
    process = F * scans + KAPPA * s3
    return {"scans": scans, "keyframes": N, "loop_closures": [{"from_kf": k} for k in from_kfs],
            "runtime": {"process_wall_s": process, "with_finish_wall_s": process + PHI * (3 * N) ** 3, "thread_cpu_s": process + PHI * (3 * N) ** 3,
                        "log_duration_s": scans / 10}, "config": {"map_half_extent_m": extent, "map_res_m": 0.04}}


class Projection(unittest.TestCase):
    def test_it_recovers_a_known_model_and_projects_with_it(self):
        cal = {"a": D.facts(run(7000, 1000, [500, 900])), "b": D.facts(run(13000, 2000, list(range(100, 2000, 10)))),
               "c": D.facts(run(2000, 1000, [100])), "d": D.facts(run(5000, 1200, [600, 700, 1100, 1150]))}
        m = D.fit(cal, "b")
        self.assertAlmostEqual(m["f_s_per_scan"], F, places=9)
        self.assertAlmostEqual(m["kappa_s_per_d3"] / KAPPA, 1.0, places=9)
        self.assertAlmostEqual(m["phi_s_per_d3"] / PHI, 1.0, places=9)
        for c in m["check"].values():
            self.assertAlmostEqual(c["process_predicted_s"] / c["process_measured_s"], 1.0, places=9)
        p = D.project(m, cal, 3000, 9000, 300.0)
        # The fit log's own closure rate and timing reproduce its own formula on the new graph.
        b = cal["b"]
        want = F * 9000 + KAPPA * b["rho"] * 3000 * b["tau"] * (3 * 3000) ** 3 + PHI * (3 * 3000) ** 3
        self.assertAlmostEqual(p["cases"]["as on b"]["cpu_s"] / want, 1.0, places=9)
        lo, hi = p["cases"]["low (fewest, earliest closures)"]["cpu_s"], p["cases"]["high (most, latest closures)"]["cpu_s"]
        self.assertLess(lo, p["cases"]["central (median rho, median tau)"]["cpu_s"])
        self.assertLess(p["cases"]["central (median rho, median tau)"]["cpu_s"], hi)
        self.assertAlmostEqual(p["memory"]["dense_normal_matrix_gb"], 8 * 9000 ** 2 / 1e9)
        self.assertAlmostEqual(p["memory"]["occupancy_grid_gb"], 8 * 15000 ** 2 / 1e9)

    def test_main(self):
        with tempfile.TemporaryDirectory() as d:
            paths = {}
            for n, r in (("a", run(7000, 1000, [500, 900])), ("b", run(13000, 2000, list(range(100, 2000, 10)))), ("p", run(9000, 3000, [], 300.0))):
                paths[n] = os.path.join(d, f"{n}.json")
                with open(paths[n], "w") as f:
                    json.dump(r, f)
            out = os.path.join(d, "o.json")
            self.assertEqual(D.main(["--calibration", f"a={paths['a']}", "--calibration", f"b={paths['b']}", "--fit", "b",
                                     "--project", f"p={paths['p']}", "--out", out, "--markdown", os.path.join(d, "o.md")]), 0)
            with open(out) as f:
                o = json.load(f)
            self.assertEqual(o["projections"]["p"]["keyframes"], 3000)
            with open(os.path.join(d, "o.md")) as f:
                self.assertIn("| both | | central (median rho, median tau) |", f.read())


if __name__ == "__main__":
    unittest.main()
