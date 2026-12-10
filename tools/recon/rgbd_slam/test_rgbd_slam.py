"""Self-tests of the RGB-D SLAM tool (run: python -I -m unittest discover -s tools/recon/rgbd_slam -p 'test_*.py').

The tests exercise the code on constructed inputs with known answers (geometry, file formats,
the scoring math, the container commands). The data-dependent checks (conventions against the
real depth images, the prefix runs) are the tool's own subcommands, check-conventions and io-check.
"""

from __future__ import annotations

import itertools
import json
import os
import random
import sys
import tempfile
import unittest
from pathlib import Path

import numpy as np
from PIL import Image

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import consistency  # noqa: E402
import conventions  # noqa: E402
import datasets  # noqa: E402
import rgbd_slam  # noqa: E402
import scoring  # noqa: E402
import systems  # noqa: E402
import views  # noqa: E402


def rot(axis, deg):
    a = np.radians(deg)
    x, y, z = np.asarray(axis, float) / np.linalg.norm(axis)
    c, s = np.cos(a), np.sin(a)
    return np.array([[c + x * x * (1 - c), x * y * (1 - c) - z * s, x * z * (1 - c) + y * s],
                     [y * x * (1 - c) + z * s, c + y * y * (1 - c), y * z * (1 - c) - x * s],
                     [z * x * (1 - c) - y * s, z * y * (1 - c) + x * s, c + z * z * (1 - c)]])


def se3(r, t):
    m = np.eye(4)
    m[:3, :3] = r
    m[:3, 3] = t
    return m


def path(n=300):
    """A smooth hand-held-like camera path, keys 0..n-1."""
    out = {}
    for i in range(n):
        s = i / 30.0
        out[float(i)] = se3(rot((0.2, 1, 0.1), 40 * np.sin(0.5 * s)), (np.sin(0.7 * s), 0.3 * np.cos(0.4 * s), 0.5 * s))
    return out


def brute_associate(first, second, max_difference=0.02, offset=0.0):
    """TUM's associate.py, verbatim in logic (all pairs, greedy)."""
    first_keys, second_keys = list(first), list(second)
    potential = sorted((abs(a - (b + offset)), a, b) for a in first_keys for b in second_keys if abs(a - (b + offset)) < max_difference)
    matches = []
    for _, a, b in potential:
        if a in first_keys and b in second_keys:
            first_keys.remove(a)
            second_keys.remove(b)
            matches.append((a, b))
    matches.sort()
    return matches


class Associate(unittest.TestCase):
    def test_matches_tum_algorithm(self):
        rng = random.Random(0)
        for _ in range(20):
            a = sorted({round(rng.uniform(0, 3), 4) for _ in range(60)})
            b = sorted({round(x + rng.uniform(-0.03, 0.03), 4) for x in a[::1] if rng.random() < 0.9})
            self.assertEqual(datasets.associate(a, b), brute_associate(a, b))

    def test_strict_threshold_and_one_to_one(self):
        self.assertEqual(datasets.associate([1.0], [1.02]), [])
        self.assertEqual(datasets.associate([1.0, 1.01], [1.005]), [(1.0, 1.005)])


class Formats(unittest.TestCase):
    def test_quaternion_round_trip(self):
        rng = np.random.default_rng(1)
        for _ in range(200):
            q = rng.normal(size=4)
            q /= np.linalg.norm(q)
            r = datasets.quat_to_rot(*q)
            self.assertTrue(np.allclose(r @ r.T, np.eye(3), atol=1e-12))
            self.assertAlmostEqual(np.linalg.det(r), 1.0, places=12)
            q2 = np.array(datasets.rot_to_quat(r))
            self.assertTrue(np.allclose(q2, q, atol=1e-9) or np.allclose(q2, -q, atol=1e-9))

    def test_tum_file_round_trip(self):
        poses = path(20)
        with tempfile.TemporaryDirectory() as d:
            f = Path(d) / "t.tum"
            datasets.write_tum_poses(f, list(poses.items()), "header")
            back = datasets.read_tum_poses(f)
            self.assertEqual(sorted(back), sorted(poses))
            for k in poses:
                self.assertTrue(np.allclose(back[k], poses[k], atol=1e-8))

    def test_replica_traj(self):
        with tempfile.TemporaryDirectory() as d:
            f = Path(d) / "traj.txt"
            m = se3(rot((0, 0, 1), 30), (1, 2, 3))
            f.write_text(" ".join(f"{v:.12f}" for v in m.ravel()) + "\n" + " ".join(f"{v:.12f}" for v in np.eye(4).ravel()) + "\n")
            t = datasets.read_replica_traj(f)
            self.assertEqual(sorted(t), [0.0, 1.0])
            self.assertTrue(np.allclose(t[0.0], m))
            f.write_text(" ".join("1" for _ in range(16)) + "\n")
            with self.assertRaises(ValueError):
                datasets.read_replica_traj(f)

    def test_rtabmap_rmse_file(self):
        # The lines rtabmap-rgbd_dataset's main.cpp fprintf's.
        text = ("Ground truth comparison:\n  translational_rmse=   0.012345\n  translational_mean=   0.010000\n"
                "  rotational_rmse=      1.500000\n")
        with tempfile.TemporaryDirectory() as d:
            f = Path(d) / "rtabmap_rmse.txt"
            f.write_text(text)
            r = scoring.read_rtabmap_rmse(f)
        self.assertEqual(r["translational_rmse"], 0.012345)
        self.assertEqual(r["rotational_rmse"], 1.5)


def frames_for(keys, rate=30.0):
    return [datasets.Frame(int(k), 1.0 + k / rate, float(k), Path(f"{int(k)}.png"), Path(f"{int(k)}d.png")) for k in keys]


class Scoring(unittest.TestCase):
    def est_from(self, gt, keys, world=np.eye(4), noise=None):
        return scoring.Estimate([int(k) for k in keys], np.array(keys, float),
                                [world @ gt[k] @ (noise(k) if noise else np.eye(4)) for k in keys], 0)

    def test_rigidly_moved_estimate_scores_zero(self):
        gt = path()
        w = se3(rot((1, 2, 3), 70), (5, -2, 1))
        m, aligned = scoring.score(self.est_from(gt, list(gt), w), gt, 30)
        self.assertLess(m["ate_m"]["rmse"], 1e-9)
        self.assertLess(m["rpe"]["translation_m"]["rmse"], 1e-9)
        self.assertLess(m["rpe"]["rotation_deg"]["rmse"], 1e-6)
        self.assertTrue(np.allclose(np.array(m["alignment"]["rotation"]), w[:3, :3].T, atol=1e-9))
        self.assertEqual(m["alignment"]["scale"], 1.0)
        for k, p in aligned:
            self.assertTrue(np.allclose(p, gt[k], atol=1e-8))

    def test_known_position_error(self):
        # Every position off by the same 3 cm along a direction that alignment cannot remove:
        # alternate +/- along the camera's own x axis. ATE RMSE is 3 cm up to the alignment's
        # small re-fit; the scale stays 1.
        gt = path()
        keys = list(gt)
        noise = lambda k: se3(np.eye(3), (0.03 if int(k) % 2 else -0.03, 0, 0))
        m, _ = scoring.score(self.est_from(gt, keys, noise=noise), gt, 30)
        self.assertAlmostEqual(m["ate_m"]["rmse"], 0.03, delta=0.002)
        self.assertEqual(m["associated_poses"], len(keys))

    def test_rpe_per_delta(self):
        # A drift of 1 cm per frame along the world x axis: over 30 frames the relative error is 30 cm.
        gt = path(200)
        keys = list(gt)
        est = scoring.Estimate([int(k) for k in keys], np.array(keys), [se3(np.eye(3), (0.01 * k, 0, 0)) @ gt[k] for k in keys], 0)
        m, _ = scoring.score(est, gt, 30)
        self.assertAlmostEqual(m["rpe"]["translation_m"]["median"], 0.30, delta=1e-6)
        self.assertEqual(m["rpe"]["pairs"], len(keys) - 30)

    def test_rpe_pairs_tolerance(self):
        # Frames: 30 apart within 3; a tie goes to the earlier key; nothing past the last key.
        keys = np.array([0.0, 1.0, 2.0, 3.5, 31.0, 33.0, 40.0])
        self.assertEqual(scoring.rpe_pairs(keys, 30.0), [(0, 4), (1, 4), (2, 4), (3, 5)])
        # TUM-like seconds: 1 s apart within 0.1 s; 1.58 + 1 is past 2.2.
        s = np.array([0.0, 0.5, 1.05, 1.58, 2.2])
        self.assertEqual(scoring.rpe_pairs(s, 1.0), [(0, 2), (1, 3)])

    def test_coverage_rule_at_ten_percent(self):
        fr = frames_for(range(100))
        at = scoring.Estimate(list(range(90)), np.arange(90.0), [np.eye(4)] * 90, 0)
        below = scoring.Estimate(list(range(89)), np.arange(89.0), [np.eye(4)] * 89, 0)
        self.assertFalse(scoring.coverage(at, fr)["excluded"])
        self.assertTrue(scoring.coverage(below, fr)["excluded"])

    def test_prefix_check(self):
        gt = path(200)
        fr = frames_for(range(200))
        w = se3(rot((0, 0, 1), 90), (3, 1, 0))
        good = self.est_from(gt, list(gt), w)
        self.assertTrue(rgbd_slam.prefix_check(good, fr, gt, 150)["ok"])
        big = scoring.Estimate(good.frame_index, good.keys, [se3(p[:3, :3], 3 * p[:3, 3]) for p in good.poses], 0)
        pc = rgbd_slam.prefix_check(big, fr, gt, 150)
        self.assertFalse(pc["ok"])
        self.assertAlmostEqual(pc["path_length_ratio"], 3.0, places=6)
        self.assertFalse(rgbd_slam.prefix_check(scoring.Estimate([], np.array([]), [], 0), fr, gt, 150)["ok"])
        # TUM-like: ground truth at 100 Hz, frames at 30 Hz a few ms off it, matched within 0.02 s.
        gt100 = {round(1000.0 + i / 100.0, 6): t for i, t in enumerate(path(600).values())}
        fr30 = [datasets.Frame(i, 1000.0 + i / 30.0 + 0.003, 1000.0 + i / 30.0 + 0.003, Path("a"), Path("b")) for i in range(150)]
        keys = sorted(gt100)
        near = [gt100[min(keys, key=lambda k: abs(k - f.gt_key))] for f in fr30]
        est = scoring.Estimate([f.index for f in fr30], np.array([f.gt_key for f in fr30]), [w @ t for t in near], 0)
        pc = rgbd_slam.prefix_check(est, fr30, gt100, 150)
        self.assertTrue(pc["ok"])
        self.assertAlmostEqual(pc["path_length_ratio"], 1.0, places=9)

    def test_estimate_stamps_to_frames(self):
        from evo.core.trajectory import PoseTrajectory3D
        fr = frames_for(range(10))
        stamps = [f.stamp for f in fr]
        # 6-decimal stamps as both systems write them; one stamp of no frame; one frame twice.
        st = [round(stamps[0], 6), round(stamps[3], 6), round(stamps[3], 6) + 1e-7, stamps[5] + 0.016, round(stamps[9], 6)]
        traj = PoseTrajectory3D(poses_se3=[np.eye(4)] * len(st), timestamps=np.array(st))
        est = scoring.to_frames(traj, fr)
        self.assertEqual(est.frame_index, [0, 3, 9])
        self.assertEqual(est.unmatched, 1)


class Consistency(unittest.TestCase):
    """Depth of a plane z = 2 m (world) rendered for two cameras; the true conventions must win."""

    def render(self, k, t_wc, h=48, w=64):
        # Plane n.p = d in world: n = (0, 0, 1), d = 2 (camera looks roughly along +z).
        v, u = np.mgrid[0:h, 0:w]
        rays = np.stack([(u - k.cx) / k.fx, (v - k.cy) / k.fy, np.ones_like(u, dtype=float)])
        r, c = t_wc[:3, :3], t_wc[:3, 3]
        dirs_w = np.tensordot(r, rays, axes=1)
        z = (2.0 - c[2]) / dirs_w[2]  # depth along the optical axis (ray z component is 1)
        return np.where(z > 0, z, 0.0)

    def test_true_hypothesis_wins(self):
        k = conventions.Intrinsics(64, 48, 50.0, 50.0, 31.5, 23.5)
        poses = {float(i): se3(rot((0, 1, 0.3), 3 * i) @ rot((1, 0, 0), -10), (0.05 * i, 0.02 * i, 0)) for i in range(6)}
        depth = {i: self.render(k, poses[float(i)]) for i in range(6)}
        pairs = [(0, 3), (1, 4), (2, 5)]
        rows = consistency.score(pairs, lambda f: depth[f], poses, lambda f, o: float(f + o), k,
                                 consistency.hypotheses(True), step=2)
        self.assertEqual(rows[0]["hypothesis"], consistency.Hypothesis(1, "c2w", 0).label())
        # Nearest-pixel sampling on a tilted plane leaves a few mm on a 64 x 48 image.
        self.assertLess(rows[0]["median_residual_m"], 0.005)
        wrong = [r for r in rows if r["fy_sign"] < 0 and r["pose"] == "c2w" and r["offset"] == 0][0]
        self.assertGreater(wrong["median_residual_m"], 5 * rows[0]["median_residual_m"])
        for r in rows[1:]:
            if r["median_residual_m"] is not None:
                self.assertGreater(r["median_residual_m"], 2 * rows[0]["median_residual_m"], r["hypothesis"])

    def test_left_handed_file_is_the_mirrored_optical_pose(self):
        # Poses written as ICL-NUIM's are (S T S of right-handed ones): the check must find fy < 0
        # on the file, and to_optical must give back the right-handed poses the depth was made with.
        k = conventions.Intrinsics(64, 48, 50.0, 50.0, 31.5, 23.5)
        poses = {float(i): se3(rot((0.3, 1, 0.2), 4 * i) @ rot((1, 0, 0), -12), (0.04 * i, 0.03 * i, 0.01 * i)) for i in range(6)}
        depth = {i: self.render(k, poses[float(i)]) for i in range(6)}
        left = {key: conventions.MIRROR_Y @ t @ conventions.MIRROR_Y for key, t in poses.items()}
        icl = conventions.DATASETS["icl"]
        for key, t in left.items():
            self.assertAlmostEqual(np.linalg.det(t[:3, :3]), 1.0, places=12)
            self.assertTrue(np.allclose(conventions.to_optical(icl, t), poses[key]))
            self.assertTrue(np.allclose(conventions.from_optical(icl, conventions.to_optical(icl, t)), t))
        rows = consistency.score([(0, 3), (1, 4), (2, 5)], lambda f: depth[f], left, lambda f, o: float(f + o), k,
                                 consistency.hypotheses(True), step=2)
        self.assertEqual(rows[0]["hypothesis"], consistency.Hypothesis(*conventions.expected_check(icl)).label())
        self.assertEqual(conventions.expected_check(conventions.DATASETS["tum"]), (1, "c2w", 0))

    def test_pick_pairs(self):
        pairs = consistency.pick_pairs(100, 5, 15)
        self.assertEqual(len(pairs), 5)
        self.assertTrue(all(b - a == 15 and b < 100 for a, b in pairs))


class Views(unittest.TestCase):
    def test_depth_conversion(self):
        with tempfile.TemporaryDirectory() as d:
            src, dst = Path(d) / "a.png", Path(d) / "b.png"
            a = np.array([[0, 6553, 13107, 65535]], dtype=np.uint16)
            Image.fromarray(a).save(src)
            views.convert_depth(src, dst, 6553.5, 5000.0)
            b = np.asarray(Image.open(dst))
            self.assertEqual(b.dtype, np.uint16)
            self.assertEqual(b.tolist(), [[0, 5000, 10000, 50000]])
            self.assertTrue(np.all(np.abs(b / 5000.0 - a / 6553.5) <= 0.5 / 5000.0 + 1e-12))

    def test_convert_jobs_in_two_processes(self):
        with tempfile.TemporaryDirectory() as d:
            jobs = []
            for i in range(5):
                src = Path(d) / f"s{i}.png"
                Image.fromarray(np.full((3, 4), 6553 * i, np.uint16)).save(src)
                jobs.append([str(src), str(Path(d) / f"d{i}.png"), 6553.5, 5000.0])
            self.assertEqual(views.convert_jobs(jobs, 2), 5)
            self.assertEqual(views.convert_jobs(jobs, 2), 0)  # finished ones are skipped
            self.assertEqual([int(np.asarray(Image.open(j[1]))[0, 0]) for j in jobs], [0, 5000, 9999, 14999, 19998])  # 6553 k / 6553.5 m at 5000 per metre, rounded

    def test_calibration_yaml(self):
        y = views.calib_yaml(conventions.DATASETS["icl"].intrinsics)
        self.assertIn("camera_name: rtabmap_calib", y)
        self.assertIn("data: [ 481.2, 0.0, 319.5, 0.0, 480.0, 239.5, 0.0, 0.0, 1.0 ]", y)
        self.assertIn("local_transform:", y)
        self.assertIn("data: [ 0.0, 0.0, 1.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0, -1.0, 0.0, 0.0 ]", y)
        o = views.orbslam3_yaml(conventions.DATASETS["replica-renders"].intrinsics, 5000.0, 30)
        for line in ("Camera1.fx: 600.000000", "Camera1.cy: 339.500000", "Camera.width: 1200", "RGBD.DepthMapFactor: 5000.0",
                     "ORBextractor.nFeatures: 1000", 'File.version: "1.0"'):
            self.assertIn(line, o)

    def test_view_of_a_replica_like_sequence(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d) / "data" / "room0"
            (root / "results").mkdir(parents=True)
            for i in range(3):
                Image.fromarray(np.full((4, 6, 3), 10 * i, np.uint8)).save(root / "results" / f"frame{i:06d}.jpg")
                Image.fromarray(np.full((4, 6), 6553 * (i + 1), np.uint16)).save(root / "results" / f"depth{i:06d}.png")
            seq = datasets.Sequence("replica-renders", "room0", root, root / "traj.txt", "Replica.zip", "")
            fr = datasets.frames(seq)
            self.assertEqual([f.stamp for f in fr], [1.0, 1.0 + 1 / 30, 1.0 + 2 / 30])
            gt = {float(i): np.eye(4) for i in range(3)}
            view = views.build(seq, fr, gt, Path(d) / "views", with_gt=True)
            self.assertEqual(view.name, "replica_renders_room0")
            names = sorted(p.name for p in (view / "rgb_sync").iterdir())
            self.assertEqual(names, ["1.000000.jpg", "1.033333.jpg", "1.066667.jpg"])
            self.assertTrue(all((view / "rgb_sync" / n).is_symlink() for n in names))
            dep = np.asarray(Image.open(view / "depth_sync" / "1.033333.png"))
            self.assertEqual(int(dep[0, 0]), 9999)  # 13106 / 6553.5 m = 1.99985 m, at 5000 per metre 9999.2
            assoc = (view / "associations.txt").read_text().splitlines()
            self.assertEqual(assoc[1], "1.033333 rgb_sync/1.033333.jpg 1.033333 depth_sync/1.033333.png")
            self.assertEqual(len(datasets.read_tum_poses(view / "groundtruth.txt")), 3)
            self.assertTrue((view / "rtabmap_calib.yaml").exists() and (view / "orbslam3.yaml").exists())
            info = json.loads((view / "view.json").read_text())
            self.assertEqual(info["frames"], 3)
            # A second view of a different frame list in the same directory is refused.
            with self.assertRaises(SystemExit):
                views.build(seq, fr[:2], gt, Path(d) / "views", with_gt=True)

    def test_sequence_dir_names(self):
        for ds in conventions.DATASETS.values():
            for s in ds.sequences:
                n = conventions.sequence_dir_name(ds.key, s)
                self.assertEqual("freiburg2" in n, ds.key == "tum", n)
                self.assertEqual("freiburg" in n, ds.key == "tum", n)


class Commands(unittest.TestCase):
    def test_rtabmap_command(self):
        c = systems.rtabmap_command("recon-rgbdslam-rtabmap-icl-kt0", Path("/d"), Path("/v"), Path("/r"))
        self.assertEqual(c[:3], ["docker", "run", "--rm"])
        for flag in (["--network", "none"], ["--cpus", "2"], ["-v", "/d:/d:ro"], ["-v", "/r:/r"], ["nice", "-n", "19"],
                     ["--Rtabmap/CreateIntermediateNodes", "true"], ["-e", "OMP_NUM_THREADS=2"], ["-e", "CUDA_VISIBLE_DEVICES="]):
            self.assertTrue(any(c[i:i + len(flag)] == flag for i in range(len(c))), flag)
        self.assertNotIn("--gpus", c)
        self.assertIn(f"introlab3it/rtabmap@{systems.RTABMAP_DIGEST}", c)
        self.assertEqual(c[-1], "/v")

    def test_orbslam3_command(self):
        c = systems.orbslam3_command("recon-rgbdslam-orbslam3-tum-pioneer-360", Path("/d"), Path("/v"), Path("/r"),
                                     systems.ORBSLAM3_TUM_SETTINGS)
        self.assertNotIn("--gpus", c)
        self.assertIn("/v:/v:ro", c)
        self.assertEqual(c[-4:], [systems.ORBSLAM3_VOCABULARY, systems.ORBSLAM3_TUM_SETTINGS, "/v", "/v/associations.txt"])
        self.assertEqual(c[:4], ["docker", "run", "--rm", "--init"])  # xvfb-run must not be PID 1
        i = c.index(systems.ORBSLAM3_IMAGE)
        self.assertEqual(c[i + 1:i + 12], ["nice", "-n", "19", "xvfb-run", "-a", "-s", "-screen 0 1280x1024x24",
                                           "stdbuf", "-oL", "-eL", systems.ORBSLAM3_BIN])
        self.assertTrue(systems.ORBSLAM3_IMAGE.endswith("-nonative"))

    def test_reported_times(self):
        log = ("Iteration 1/3: camera=14ms, odom(quality=0/816, kfs=1)=23ms, slam=36ms\n"
               "Iteration 2/3: camera=14ms, odom(quality=297/816, kfs=1)=23ms, slam=36ms *\nTotal time=10.379663s\n")
        r = systems.reported_times("rtabmap", log)
        self.assertEqual(r["total_s"], 10.379663)
        self.assertEqual(r["log_events"], {"odometry_lost_frames": 1, "odometry_resets": 0, "loop_closures": 1})
        o = systems.reported_times("orbslam3", "Creation of new map with id: 0\nmedian tracking time: 0.025\n"
                                               "mean tracking time: 0.03\nCreation of new map with id: 1\n")
        self.assertEqual((o["median_tracking_s"], o["mean_tracking_s"], o["log_events"]["maps_created"]), (0.025, 0.03, 2))

    def test_rtabmap_export_and_collect(self):
        c = systems.rtabmap_export_command("recon-rgbdslam-rtabmap-tum-pioneer-slam-export", Path("/r"))
        i = c.index("rtabmap-export")
        self.assertEqual(c[i:], ["rtabmap-export", "--poses", "--poses_format", "1", "--opt", "2", "--output", "rtabmap_export",
                                 "--output_dir", "/r", "/r/rtabmap.db"])
        self.assertIn("--cpus", c)
        with tempfile.TemporaryDirectory() as d:
            raw = Path(d)
            with self.assertRaises(SystemExit):
                systems.collect("rtabmap", raw)
            (raw / "rtabmap_export_poses.txt").write_text("1.0 0 0 0 0 0 0 1\n")
            with self.assertRaises(SystemExit):  # the database export never stands in for the tool's file
                systems.collect("rtabmap", raw)
            (raw / "rtabmap_poses.txt").write_text("1.0 0 0 0 0 0 0 1\n")
            self.assertEqual(systems.collect("rtabmap", raw).name, "rtabmap_poses.txt")
            fr = frames_for(range(3))
            agree = rgbd_slam.export_agreement(raw, fr)
            self.assertEqual((agree["common_frames"], agree["max_position_difference_m"]), (1, 0.0))

    def test_convert_command(self):
        c = systems.convert_command("recon-rgbdslam-convert-x", Path("/d"), Path("/v"), Path("/v/convert_jobs.json"))
        self.assertIn("/d:/d:ro", c)
        self.assertIn("/v:/v", c)
        self.assertIn(f"{systems.HERE}:{systems.HERE}:ro", c)
        self.assertIn(f"{sys.prefix}:{sys.prefix}:ro", c)
        i = c.index(systems.UBUNTU_BASE)
        self.assertEqual(c[i + 1:i + 7], ["nice", "-n", "19", sys.executable, "-I", str(systems.HERE / "rgbd_slam.py")])
        self.assertEqual(c[-4:], ["convert-depth", "/v/convert_jobs.json", "--workers", "2"])
        self.assertNotIn("--gpus", c)

    def test_container_names(self):
        for sysname, ds in itertools.product(rgbd_slam.SYSTEMS, conventions.DATASETS.values()):
            for s in ds.sequences:
                n = systems.container_name(sysname, ds.key, s)
                self.assertTrue(n.startswith("recon-rgbdslam-") and "_" not in n, n)

    def test_batch_order(self):
        items = rgbd_slam.batch_items("all", "all")
        self.assertEqual(len(items), 16)
        self.assertEqual(items[0], ("icl", "kt0"))
        self.assertEqual([d for d, _ in items[:12]], ["icl"] * 4 + ["replica-renders"] * 8)
        self.assertEqual(rgbd_slam.batch_items("tum", "all")[-1], ("tum", "pioneer_slam3"))

    def test_summary(self):
        with tempfile.TemporaryDirectory() as d:
            runs = Path(d)
            f = runs / "rtabmap" / "icl" / "kt0" / "metrics.json"
            f.parent.mkdir(parents=True)
            st = {"rmse": 0.0135, "mean": 0.0122, "max": 0.0426}
            f.write_text(json.dumps({"coverage": {"frames_with_pose": 1509, "frames_total": 1509, "missing_share": 0.0},
                                     "scored": True, "runtime_s": 120.4, "associated_poses": 1508, "ate_m": st,
                                     "rpe": {"delta": 30.0, "delta_units": "frames", "translation_m": {"rmse": 0.0117},
                                             "rotation_deg": {"rmse": 0.575}},
                                     "rtabmap_own_rmse": {"translational_rmse": 0.013467}, "io_prefix_check": {"ok": True}}))
            g = runs / "orbslam3" / "tum" / "pioneer_360" / "metrics.json"
            g.parent.mkdir(parents=True)
            g.write_text(json.dumps({"coverage": {"frames_with_pose": 10, "frames_total": 100, "missing_share": 0.9},
                                     "scored": False, "runtime_s": 50.0}))
            rows = rgbd_slam.summary_rows(runs)
            self.assertEqual(len(rows), 32)
            by = {(r["system"], r["dataset"], r["sequence"]): r for r in rows}
            self.assertEqual(by[("rtabmap", "icl", "kt0")]["status"], "scored")
            self.assertEqual(by[("orbslam3", "tum", "pioneer_360")]["status"], "excluded")
            self.assertEqual(by[("orbslam3", "icl", "kt0")]["status"], "not run")
            table = rgbd_slam.summary_table(rows)
            self.assertIn("| rtabmap | icl | kt0 | scored | 1509/1509 | 1.35 | 1.22 | 4.26 | 1.17 | 0.57 | 30 frames | 1.35 | 120 |", table)
            self.assertTrue(all(line.count("|") == table[0].count("|") for line in table))

    def test_prereg_gate(self):
        with self.assertRaises(SystemExit):
            rgbd_slam.prereg_blob("0" * 40)


if __name__ == "__main__":
    unittest.main()
