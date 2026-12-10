"""Self-test of relations.py on synthetic trajectories (no dataset).

    python -I tools/recon/slam2d/test_relations.py
"""

import json
import math
import os
import sys
import tempfile
import unittest

import numpy as np

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import relations as R  # noqa: E402


def path_poses(n=60, seed=0):
    """A wandering planar path, one pose per 0.2 s."""
    rng = np.random.default_rng(seed)
    p = [np.array([1.0, -2.0, 0.3])]
    for _ in range(n - 1):
        p.append(R.compose(p[-1], np.array([0.15 + 0.05 * rng.random(), 0.02 * rng.standard_normal(), 0.2 * rng.standard_normal()])))
    return np.arange(n) * 0.2 + 1000.0, np.array(p)


def relations_of(t, poses, pairs):
    return [R.Relation(t[i], t[j], R.between(poses[i], poses[j])) for i, j in pairs]


def tum_text(t, poses):
    return "".join(f"{ti:.6f} {p[0]:.9f} {p[1]:.9f} 0 0 0 {math.sin(p[2] / 2):.12f} {math.cos(p[2] / 2):.12f}\n" for ti, p in zip(t, poses))


class Algebra(unittest.TestCase):
    def test_compose_inverse_between(self):
        a, b = np.array([1.0, 2.0, 0.7]), np.array([-0.3, 0.5, -1.2])
        np.testing.assert_allclose(R.between(a, R.compose(a, b)), b, atol=1e-12)
        np.testing.assert_allclose(R.compose(a, R.inverse(a)), [0, 0, 0], atol=1e-12)
        self.assertAlmostEqual(float(R.wrap(3 * math.pi)), -math.pi)

    def test_kummerle_error_is_metric_evaluators_vector_difference(self):
        # metricEvaluator: delta = slamCV - realCV on (x, y, yaw), angle normalised; translational
        # error sqrt(dx² + dy²) with weights {1,1,1,0,0,0}, rotational |dyaw| with {0,0,0,1,1,1}.
        rng = np.random.default_rng(3)
        for _ in range(200):
            d = rng.standard_normal(3) * [2, 2, 1.5]
            s = d + rng.standard_normal(3) * [0.2, 0.2, 0.3]
            et, er = R.relation_error(s, d, "kummerle")
            self.assertAlmostEqual(et, math.hypot(s[0] - d[0], s[1] - d[1]), places=12)
            self.assertAlmostEqual(er, abs(float(R.wrap(s[2] - d[2]))), places=12)

    def test_the_two_conventions_differ_by_the_rotation_error(self):
        truth, est = np.array([1.0, 0.0, 0.0]), np.array([1.0, 0.1, 0.05])
        et, er = R.relation_error(est, truth, "kummerle")
        self.assertAlmostEqual(et, 0.1, places=12)
        self.assertAlmostEqual(er, 0.05, places=12)
        ct, cr = R.relation_error(est, truth, "cartographer")
        # δ ⊕ δ*⁻¹ = (1 − cos 0.05, 0.1 − sin 0.05, 0.05)
        self.assertAlmostEqual(ct, math.hypot(1 - math.cos(0.05), 0.1 - math.sin(0.05)), places=12)
        self.assertAlmostEqual(cr, 0.05, places=12)
        with self.assertRaises(ValueError):
            R.relation_error(est, truth, "other")


class Scoring(unittest.TestCase):
    def test_truth_scores_zero_in_any_frame(self):
        t, p = path_poses()
        rel = relations_of(t, p, [(0, 5), (3, 40), (10, 59), (20, 21)])
        moved = R.compose(np.array([5.0, -3.0, 2.0]), p)  # the same path in another map frame
        for poses in (p, moved):
            rows, s = R.score(rel, R.Trajectory(t, poses), None)
            self.assertEqual(s["scored"], 4)
            self.assertLess(s["translational_m"]["max"], 1e-9)
            self.assertLess(s["rotational_deg"]["max"], 1e-7)
            self.assertEqual(s["endpoints"]["exact"], 8)

    def test_a_known_error_and_the_n_minus_1_std(self):
        t, p = path_poses()
        rel = relations_of(t, p, [(0, 1), (10, 11)])
        q = p.copy()
        q[1] = R.compose(p[1], np.array([0.03, 0.04, 0.0]))  # 5 cm off at the end of the first relation
        rows, s = R.score(rel, R.Trajectory(t, q), None)
        self.assertAlmostEqual(rows[0][2], 0.05, places=9)
        self.assertAlmostEqual(rows[1][2], 0.0, places=9)
        self.assertAlmostEqual(s["translational_m"]["mean"], 0.025, places=9)
        self.assertAlmostEqual(s["translational_m"]["std"], math.sqrt(2 * 0.025**2), places=9)  # n − 1
        self.assertAlmostEqual(s["translational_sq_m2"]["mean"], 0.05**2 / 2, places=12)
        # Both relations span 0.2 s: both are short.
        self.assertEqual((s["by_time_gap"]["short"]["translational_m"]["n"], s["by_time_gap"]["long"]["translational_m"]["n"]), (2, 0))
        self.assertAlmostEqual(s["by_time_gap"]["short"]["translational_m"]["mean"], 0.025, places=9)

    def test_nearest_within_a_tenth_else_corrected_by_odometry(self):
        t, p = path_poses()
        rel = relations_of(t, p, [(1, 7), (2, 30), (4, 5)])
        # The system keeps every 5th pose (exact); the odometry is exact at every time.
        keep = np.arange(0, len(t), 5)
        odo = R.Trajectory(t, R.compose(np.array([9.0, 9.0, -1.0]), p))  # odometry in its own frame
        rows, s = R.score(rel, R.Trajectory(t[keep], p[keep]), odo)
        self.assertLess(s["translational_m"]["max"], 1e-9)
        self.assertEqual(s["endpoints"]["corrected_by_odometry"], 4)  # t1, t2, t4, t7 (0.2-0.4 s from a kept pose)
        self.assertEqual(s["endpoints"]["exact"], 2)
        # Within 0.1 s the nearest pose is taken as it is (no correction).
        lk = R.pose_nearest(R.Trajectory(t, p), odo, t[3] + 0.09)
        self.assertFalse(lk.corrected)
        np.testing.assert_allclose(lk.pose, p[3])
        # Without odometry the nearest pose is used whatever its distance (the tool's warning case).
        lk = R.pose_nearest(R.Trajectory(t[keep], p[keep]), None, t[2])
        np.testing.assert_allclose(lk.pose, p[0])
        self.assertTrue(math.isclose(lk.dt, 0.4))

    def test_ties_take_the_first_pose_in_file_order(self):
        tr = R.Trajectory(np.array([1.0, 1.5, 1.0]), np.array([[0.0, 0, 0], [1.0, 0, 0], [2.0, 0, 0]]))
        self.assertEqual(R.nearest_index(tr.t, 1.25), 0)  # exactly halfway: the earlier entry
        self.assertEqual(R.nearest_index(tr.t, 1.0), 0)  # a repeated time: its first entry

    def test_interpolation_lookup(self):
        tr = R.Trajectory(np.array([0.0, 1.0]), np.array([[0.0, 0.0, 3.0], [2.0, 4.0, -3.0]]))
        lk = R.pose_interpolated(tr, 0.25)
        np.testing.assert_allclose(lk.pose[:2], [0.5, 1.0])
        # Heading through ±π the short way: 3.0 → −3.0 is +0.283 rad.
        self.assertAlmostEqual(float(lk.pose[2]), float(R.wrap(3.0 + 0.25 * (2 * math.pi - 6.0))), places=12)
        # Outside the span: the first or last pose, as Cartographer's tool does.
        np.testing.assert_allclose(R.pose_interpolated(tr, 1.5).pose, tr.pose[1])
        np.testing.assert_allclose(R.pose_interpolated(tr, -0.5).pose, tr.pose[0])
        t, p = path_poses()
        rel = relations_of(t, p, [(0, 59)])
        rows, s = R.score(rel + [R.Relation(t[-1] + 1, t[0], R.between(p[-1], p[0]))], R.Trajectory(t, p), None, lookup="interpolate")
        self.assertEqual((s["scored"], s["endpoints"]["outside_trajectory_span"]), (2, 1))
        self.assertLess(s["translational_m"]["max"], 1e-9)


class Files(unittest.TestCase):
    def test_readers_and_the_command_line(self):
        t, p = path_poses(20)
        with tempfile.TemporaryDirectory() as d:
            tum, rel, exp, out, err = (os.path.join(d, n) for n in ("a.tum", "a.relations", "a.jsonl", "o.json", "e.tsv"))
            with open(tum, "w") as f:
                f.write("# t x y z qx qy qz qw\n" + tum_text(t, p))
            with open(rel, "w") as f:
                for r in relations_of(t, p, [(0, 3), (5, 19)]):
                    f.write(f"{r.t1:.6f} {r.t2:.6f} {r.delta[0]:.6f} {r.delta[1]:.6f} 0.000000 0.000000 -0.000000 {r.delta[2]:.6f}\n")
            with open(exp, "w") as f:
                f.write(json.dumps({"kind": "header", "format": "vigil-slamlog-export/1", "laser_tag": "FLASER"}) + "\n")
                for ti, pi in zip(t, p):
                    f.write(json.dumps({"kind": "laser", "t": ti, "robot": list(pi)}) + "\n")
            traj = R.read_tum(tum)
            np.testing.assert_allclose(traj.pose, p, atol=1e-8)
            odo, src = R.read_export_odometry(exp)
            self.assertEqual(src, "FLASER odometry poses")
            # ODOM messages, when the log has them, are the odometry (the tool's rule).
            with open(exp, "a") as f:
                f.write(json.dumps({"kind": "odom", "t": 1.0, "pose": [0, 0, 0]}) + "\n")
            odo, src = R.read_export_odometry(exp)
            self.assertEqual((src, len(odo.t)), ("ODOM", 1))
            # The odometry reference row: the laser messages' odometry, whatever ODOM holds.
            odo, src = R.read_export_odometry(exp, laser_only=True)
            self.assertEqual((src, len(odo.t)), ("FLASER odometry poses", 20))
            self.assertEqual(R.main(["--relations", rel, "--trajectory", "odometry", "--log-export", exp, "--out", out]), 0)
            with open(out) as f:
                s = json.load(f)
            self.assertEqual(s["inputs"]["trajectory"]["path"], "odometry")
            self.assertLess(s["translational_m"]["max"], 2e-6)  # the export's poses are the truth here
            self.assertEqual(R.main(["--relations", rel, "--trajectory", tum, "--out", out, "--errors", err]), 0)
            with open(out) as f:
                s = json.load(f)
            self.assertEqual(s["scored"], 2)
            self.assertLess(s["translational_m"]["max"], 2e-6)  # the file's 6 decimals
            with open(err) as f:
                self.assertEqual(len(f.readlines()), 3)
            with open(rel, "a") as f:
                f.write("1 2 0 0 0.5 0 0 0\n")
            with self.assertRaises(ValueError):
                R.read_relations(rel)


if __name__ == "__main__":
    unittest.main()
