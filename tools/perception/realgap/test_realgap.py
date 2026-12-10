"""Self-test of the gap tools on synthetic frames (no data, no model).

    REALGAP_WORK=<scratch dir> python -I -m unittest discover -s tools/perception/realgap
(tests that write files skip without REALGAP_WORK.)
"""

import json
import os
import re
import tempfile
import unittest
from pathlib import Path

import numpy as np

import attrib
import chain
import fg
import frames as fr
import imstats
import infer

REPO = Path(__file__).resolve().parents[3]


def rust(rel: str) -> str:
    return (REPO / rel).read_text()


class Frames(unittest.TestCase):
    def test_input_tensor_is_the_products(self):
        img = np.full((fr.H, fr.W), 255, np.uint8)
        x = fr.input_tensor(img)
        self.assertEqual(x.shape, (1, 1, 192, 320))
        self.assertTrue((x[0, 0, :6] == 0).all() and (x[0, 0, -6:] == 0).all() and (x[0, 0, 6:186] == 1).all())
        spec = rust("code/crates/vigil-perception/src/spec.rs")
        self.assertIn("pub const PAD_TOP: usize = 6;", spec)
        self.assertIn("pub const STRIDE: usize = 4;", spec)
        self.assertIn("p as f32 / 255.0", rust("code/crates/vigil-perception/src/model.rs"))

    def test_posture_order_is_the_contracts(self):
        src = rust("code/crates/vigil-contract/src/perception.rs")
        block = src[src.index("pub const ALL: [PerceivedPosture; 8] = [") :].split("];", 1)[0]
        self.assertEqual(re.findall(r"PerceivedPosture::(\w+)", block), fr.POSTURES)
        self.assertEqual([fr.POSTURES[k] for k in fr.FLOOR], ["LyingOnFloor", "SittingOnFloor"])

    def test_to_grid_places_cells_below_the_padding(self):
        m = np.zeros((fr.H, fr.W), bool)
        m[0:2, 0:4] = True  # the image's first rows: grid row 1 (the pad is 6 px)
        g = fr.to_grid(m)
        self.assertEqual(g.shape, (48, 80))
        self.assertAlmostEqual(float(g[1, 0]), 0.5)
        self.assertEqual(float(g[0, 0]), 0.0)

    def test_steps_are_every_sixth_from_each_sequences_first(self):
        work = os.environ.get("REALGAP_WORK")
        if not work:
            self.skipTest("REALGAP_WORK not set")
        with tempfile.TemporaryDirectory(dir=work) as d:
            rows = [{"sequence": q, "frame": k, "label": -1} for q, n in (("a", 13), ("b", 7)) for k in range(1, n + 1)]
            Path(d, "index.jsonl").write_text("".join(json.dumps(r) + "\n" for r in rows))
            Path(d, "frames.u8").write_bytes(bytes(len(rows) * fr.W * fr.H))
            s = fr.RealSet(Path(d))
            self.assertEqual(s.steps(6), [0, 6, 12, 13, 19])


class Heads(unittest.TestCase):
    def test_softmax_and_sigmoid(self):
        outs = [np.zeros((1, 8, 48, 80)), np.zeros((1, 8, 48, 80)), np.zeros((1, 14, 48, 80)), np.zeros((1, 1, 96, 160))]
        outs[0][0, 3] = 10.0
        h = infer.heads(outs)
        self.assertTrue(np.allclose(h["seg"].sum(0), 1.0))
        self.assertGreater(float(h["seg"][3].min()), 0.99)
        self.assertTrue(np.allclose(h["heat"], 0.5))
        self.assertEqual(h["depth"].shape, (96, 160))
        self.assertIn("1.0 / (1.0 + (-x).exp())", rust("code/crates/vigil-perception/src/decode.rs"))


class ChangeMask(unittest.TestCase):
    def test_person_is_the_change_and_its_pieces(self):
        bg = np.full((fr.H, fr.W), 100.0, np.float32)
        img = bg.copy()
        img[50:100, 100:140] = 200  # the body
        img[105:115, 100:120] = 20  # a dark piece of the same body, 5 px below
        img[10:13, 300:303] = 255  # speckle, removed by the opening
        img[150:170, 10:20] = 200  # far away, 200 px: below MIN_AREA and not near
        m = fg.person_mask(img, bg)
        self.assertTrue(m[60:90, 110:130].all())
        self.assertTrue(m[107:113, 102:118].all())
        self.assertFalse(m[150:170, 10:20].any() or m[10:13, 300:303].any())
        self.assertFalse(fg.person_mask(bg, bg).any())

    def test_exposure_matching(self):
        bg = np.full((fr.H, fr.W), 100.0, np.float32)
        self.assertTrue(np.allclose(fg.matched(bg, (bg * 1.2).astype(np.uint8)), 120.0))

    def test_components(self):
        m = np.zeros((5, 5), bool)
        m[0, 0] = m[1, 1] = m[4, 4] = True
        self.assertEqual(fg.components(m, eight=True)[1], 2)
        self.assertEqual(fg.components(m, eight=False)[1], 3)


class Attribution(unittest.TestCase):
    def grids(self):
        seg = np.zeros((8, 48, 80), np.float32)
        seg[6] = 1.0  # wall everywhere
        post = np.zeros((8, 48, 80), np.float32)
        post[4] = 1.0  # walking everywhere
        return seg, post

    def test_false_and_real_people(self):
        seg, post = self.grids()
        seg[:, 10:14, 10:14] = 0
        seg[3, 10:14, 10:14] = 1  # a ghost, 16 cells, walking
        seg[:, 30:34, 40:48] = 0
        seg[3, 30:34, 40:48] = 1  # the real person, 32 cells
        post[:, 30:34, 40:48] = 0
        post[6, 30:34, 40:48] = 1  # lying on the floor
        truth = np.zeros((48, 80), bool)
        truth[30:34, 40:48] = True
        r = attrib.frame_record(seg, post, truth)
        self.assertEqual((len(r["people"]), r["false_people"]), (2, 1))
        self.assertTrue(r["floor_by_real"] and not r["floor_by_false"])
        self.assertAlmostEqual(r["found_share"], 1.0)
        self.assertEqual(r["real_posture"], "LyingOnFloor")
        self.assertEqual(attrib.outcome(r, 1), "TP")
        self.assertEqual(attrib.outcome(r, -1), "FP, real person's posture")
        self.assertEqual(attrib.outcome(r, 0), "not scored")

    def test_regions_drop_small_ones_like_the_decoder(self):
        self.assertIn("pub const MIN_PERSON_CELLS: usize = 6;", rust("code/crates/vigil-perception/src/decode.rs"))
        lab = np.zeros((48, 80), np.int64)
        lab[0, 0:5] = 3
        lab[5, 0:6] = 3
        self.assertEqual([int(r.sum()) for r in attrib.regions(lab, 3)], [6])

    def test_a_missed_person_and_a_lucky_ghost(self):
        seg, post = self.grids()
        seg[:, 10:14, 10:14] = 0
        seg[3, 10:14, 10:14] = 1
        post[:, 10:14, 10:14] = 0
        post[6, 10:14, 10:14] = 1  # a ghost lying on the floor
        truth = np.zeros((48, 80), bool)
        truth[30:34, 40:48] = True  # the real person, marked wall
        r = attrib.frame_record(seg, post, truth)
        self.assertEqual(attrib.outcome(r, 1), "TP only by a false person")
        self.assertEqual(attrib.outcome(r, -1), "FP, false person")
        self.assertEqual(r["truth_classes"], {"wall": 32})
        seg[3, 10:14, 10:14] = 0
        seg[6, 10:14, 10:14] = 1
        r = attrib.frame_record(seg, post, truth)
        self.assertEqual(attrib.outcome(r, 1), "FN, real person not marked")
        self.assertEqual(attrib.outcome(r, -1), "TN")


class Boxes(unittest.TestCase):
    def test_box_mask_and_box_truth(self):
        m = attrib.box_mask([[10.2, 20.0, 30.0, 40.5], [300, 170, 400, 200]])
        self.assertTrue(m[20:41, 10:30].all())
        self.assertEqual(int(m[:, :].sum()), 21 * 20 + 10 * 20)
        work = os.environ.get("REALGAP_WORK")
        if not work:
            self.skipTest("REALGAP_WORK not set")
        with tempfile.TemporaryDirectory(dir=work) as d:
            rows = [{"sequence": "v1", "subject": "subject-02", "frame": 1, "label": 1, "boxes": [[160, 120, 192, 136]]}]
            Path(d, "index.jsonl").write_text(json.dumps(rows[0]) + "\n")
            Path(d, "frames.u8").write_bytes(bytes(fr.W * fr.H))
            s = fr.RealSet(Path(d))
            seg = np.zeros((1, 8, 48, 80), np.float32)
            seg[0, 6] = 1.0
            post = np.zeros((1, 8, 48, 80), np.float32)
            post[0, 6] = 1.0
            # The person's box spans grid rows (120+6)/4 .. (136+6)/4 and columns 40 .. 48: mark them person.
            seg[0, :, 32:35, 40:48] = 0
            seg[0, 3, 32:35, 40:48] = 1
            z = {"index": np.array([0]), "seg": seg, "posture": post}
            r = attrib.real_records(z, s, None)[0]
            self.assertEqual((r["false_people"], r["outcome"]), (0, "TP"))


class Chain(unittest.TestCase):
    def test_constants_are_the_rust_ones(self):
        self.assertIn(f"pub const FLOOR_CONFIRM_FRAMES: u32 = {chain.FLOOR_CONFIRM_FRAMES};", rust("code/crates/vigil-perception/src/state.rs"))
        cfg = rust("code/crates/vigil-care/src/config.rs")
        reg = cfg[cfg.index("pub fn part_e_registered") :][:2000]
        self.assertIn(f"debounce_s: {chain.DEBOUNCE_S},", reg)
        f = rust("code/crates/vigil-perception-lab/src/fall.rs")
        self.assertIn(f"pub const DETECT_WINDOW_S: f32 = {chain.DETECT_WINDOW_S};", f)
        self.assertIn(f"pub const EARLY_S: f32 = {chain.EARLY_S};", f)
        rd = rust("code/crates/vigil-perception-lab/src/realdata.rs")
        self.assertIn(f"pub const STEP: usize = {chain.STEP};", rd)
        self.assertIn(f"pub const FPS: f32 = {chain.FPS};", rd)

    def test_the_alarm_comes_a_second_after_the_floor(self):
        times = [k * 0.2 for k in range(20)]
        st, al = chain.run(times, [k >= 5 for k in range(20)])
        self.assertAlmostEqual(st, 1.4)
        self.assertAlmostEqual(al, 2.0)
        # Two floor steps then up: no state; the sequence ending early: no alarm.
        self.assertEqual(chain.run(times, [k in (3, 4) for k in range(20)]), (None, None))
        st, al = chain.run(times[:9], [k >= 5 for k in range(9)])
        self.assertAlmostEqual(st, 1.4)
        self.assertIsNone(al)

    def test_window(self):
        self.assertTrue(chain.in_window(9.0, 10.0) and chain.in_window(40.0, 10.0))
        self.assertFalse(chain.in_window(8.9, 10.0) or chain.in_window(40.1, 10.0) or chain.in_window(None, 10.0))


class Stats(unittest.TestCase):
    def test_noise_estimate_finds_added_noise(self):
        rng = np.random.default_rng(0)
        flat = np.full((fr.H, fr.W), 120.0, np.float32)
        for sigma in (2.0, 6.0):
            est = imstats.noise_sigma(flat + rng.normal(0, sigma, flat.shape).astype(np.float32))
            self.assertAlmostEqual(est, sigma, delta=0.2 * sigma)

    def test_spectrum_slope_of_brown_noise(self):
        rng = np.random.default_rng(1)
        h, w = fr.H, fr.W
        fy = np.fft.fftfreq(h)[:, None]
        fx = np.fft.fftfreq(w)[None, :]
        f = np.hypot(fx, fy)
        f[0, 0] = 1.0
        spec = (rng.normal(size=(h, w)) + 1j * rng.normal(size=(h, w))) / f  # power ~ f^-2
        img = np.real(np.fft.ifft2(spec)).astype(np.float32)
        self.assertAlmostEqual(imstats.spectrum_slope(img), -2.0, delta=0.35)

    def test_person_contrast_and_rings(self):
        img = np.full((fr.H, fr.W), 50, np.uint8)
        person = np.zeros((fr.H, fr.W), bool)
        person[80:100, 150:170] = True
        img[person] = 150
        d = imstats.frame_stats(img, person)
        self.assertAlmostEqual(d["person_over_rest"], 3.0, places=5)
        self.assertAlmostEqual(d["person_cv"], 0.0, places=6)
        self.assertGreater(d["ring0"], d["ring3"])


class BoxClip(unittest.TestCase):
    """imstats.py's box clip (RV-B, row R2): fg.py's mask inside the one label box grown by 8 px, else the frame
    keeps no person statistics, with its reason."""

    BOX = [100, 50, 140, 130]

    def mask(self, x0: int, y0: int, x1: int, y1: int) -> np.ndarray:
        m = np.zeros((fr.H, fr.W), bool)
        m[y0:y1, x0:x1] = True
        return m

    def test_the_clip_keeps_the_mask_inside_the_grown_box_and_names_every_frame_it_leaves_out(self):
        inside = self.mask(105, 60, 135, 120)
        person, why = imstats.box_clip(inside, [self.BOX])
        self.assertIsNone(why)
        self.assertTrue((person == inside).all())
        # The grown box reaches 8 px past each edge, and no further.
        wide = self.mask(92, 42, 148, 138) | self.mask(91, 60, 92, 61)
        person, why = imstats.box_clip(wide, [self.BOX])
        self.assertEqual((why, int(person.sum())), (None, 56 * 96))
        cases = [
            (inside, [], "no box"),
            (inside, [self.BOX, [10, 10, 30, 30]], "more than one box"),
            (None, [self.BOX], "no mask"),
            (np.zeros((fr.H, fr.W), bool), [self.BOX], "no mask"),
            (self.mask(200, 10, 220, 30), [self.BOX], "no mask pixel inside the box"),
            (self.mask(100, 60, 120, 70) | self.mask(200, 0, 221, 10), [self.BOX], "less than half of the mask inside the box"),
        ]
        for m, boxes, reason in cases:
            self.assertEqual(imstats.box_clip(m, boxes), (None, reason), reason)
        self.assertEqual(set(r for _, _, r in cases), set(imstats.LEFT_OUT))
        # Exactly half inside is kept.
        person, why = imstats.box_clip(self.mask(100, 60, 120, 70) | self.mask(200, 0, 220, 10), [self.BOX])
        self.assertEqual((why, int(person.sum())), (None, 200))
        self.assertEqual((imstats.GROW_PX, imstats.INSIDE_MIN), (8, 0.5))

    def test_a_caucafall_set_is_clipped_counted_by_subject_and_lighting_and_needs_c1(self):
        work = os.environ.get("REALGAP_WORK")
        if not work:
            self.skipTest("REALGAP_WORK not set")
        import c1 as c1mod

        examples = json.loads((Path(c1mod.__file__).parent / "c1_examples.json").read_text())
        with tempfile.TemporaryDirectory(dir=work) as d:
            d = Path(d)
            boxes = [[self.BOX], [self.BOX], [], [self.BOX, self.BOX], [self.BOX], [self.BOX]]
            light = ["ir", "colour", "ir", "ir", "ir", "ir"]
            subj = ["subject-02", "subject-02", "subject-02", "subject-05", "subject-05", "subject-05"]
            rows = [{"subject": s, "sequence": f"{s}/Walk", "activity": "Walk", "frame": k, "t": k / 23, "label": -1, "boxes": b, "lighting": li} for k, (s, b, li) in enumerate(zip(subj, boxes, light))]
            side = d / "dev"
            side.mkdir()
            (side / "index.jsonl").write_text("".join(json.dumps(r) + "\n" for r in rows))
            (side / "frames.u8").write_bytes(bytes(len(rows) * fr.W * fr.H))
            (side / "prepared.json").write_text(json.dumps({"dataset": "CAUCAFall", "c1_items_sha256": examples["base"]["items_sha256"], "fit": "pillarbox", "subjects": ["subject-02", "subject-05"]}))
            ok = self.mask(105, 60, 135, 120)
            masks = np.stack([ok, ok, ok, ok, self.mask(200, 10, 220, 30), ok])
            np.savez_compressed(d / "fg.npz", index=np.arange(len(rows)), mask=np.packbits(masks, axis=-1), shape=np.asarray(masks.shape), background=np.asarray("room"))
            c1 = d / "c1.json"
            c1.write_text(json.dumps(examples["base"]))
            spec = f"dev={side}:fg={d / 'fg.npz'}"
            with self.assertRaises(SystemExit) as e:
                imstats.set_rows(spec, 0, 0, 0)
            self.assertIn("--c1 FILE", str(e.exception))
            name, stats, clip = imstats.set_rows(spec, 0, 0, 0, c1_path=c1)
            self.assertEqual((name, len(stats), clip["kept"]), ("dev", 6, 3))
            self.assertEqual(clip["left_out"], {"no box": 1, "more than one box": 1, "no mask": 0, "no mask pixel inside the box": 1, "less than half of the mask inside the box": 0})
            self.assertEqual(clip["kept_by_subject_lighting"], {"subject-02": {"colour": 1, "ir": 1}, "subject-05": {"ir": 1}})
            self.assertEqual(sum("person_over_rest" in r for r in stats), 3, "a frame left out keeps its other statistics only")
            _, stats, clip = imstats.set_rows(spec, 0, 0, 0, lighting="ir", c1_path=c1)
            self.assertEqual((len(stats), clip["kept"], clip["kept_by_subject_lighting"]), (5, 2, {"subject-02": {"ir": 1}, "subject-05": {"ir": 1}}))
            out_json, out_md = d / "s.json", d / "s.md"
            self.assertEqual(imstats.main(["--set", spec, "--c1", str(c1), "--out-json", str(out_json), "--out-md", str(out_md)]), 0)
            self.assertEqual(json.loads(out_json.read_text())["dev"]["person_clip"]["kept"], 3)
            self.assertIn("the box clip (label box grown by 8 px) keeps a person in 3 frames", out_md.read_text())


class Probes(unittest.TestCase):
    def test_tone_map_carries_one_distribution_onto_another(self):
        import probes

        src = np.repeat(np.arange(0, 128, dtype=np.uint8), 4)
        ref = np.repeat(np.arange(128, 256, dtype=np.uint8), 4)
        lut = probes.tone_map(src, ref)
        self.assertTrue(np.all(np.abs(lut[src].astype(int) - ref.astype(int)) <= 1))
        self.assertTrue(np.all(np.diff(lut.astype(int)) >= 0))

    def test_product_rays_are_calib_rs(self):
        import probes

        # The installation and the lens, as the Rust sources state them.
        self.assertIn("camera_mount: [4.38, 0.12, 2.36]", rust("code/crates/vigil-hw/src/room.rs"))
        self.assertIn("camera_axis: [-0.62, 0.55, -0.56]", rust("code/crates/vigil-hw/src/room.rs"))
        self.assertIn("fov_deg: [102.0, 67.0]", rust("code/crates/vigil-world/src/devices.rs"))
        self.assertIn("f_px: (width as f64 / 2.0) / (hfov_deg.to_radians() / 2.0)", rust("code/crates/vigil-perception/src/calib.rs"))
        pts, ok = probes.product_rays()
        a = probes.CAM_AXIS / np.linalg.norm(probes.CAM_AXIS)
        expect = probes.CAM_POS[:2] + (-probes.CAM_POS[2] / a[2]) * a[:2]
        # Pixel (159, 89)'s centre is half a pixel from the principal point: within a few cm of the axis' floor point.
        self.assertTrue(ok[89, 159])
        self.assertLess(float(np.linalg.norm(pts[89, 159] - expect)), 0.05)
        # The top rows look above the horizon (no floor), the bottom rows reach it.
        self.assertFalse(ok[0].all())
        self.assertTrue(ok[-1].all())

    def test_carry_moves_an_overhead_patch_onto_the_floor(self):
        import probes

        img = np.zeros((fr.H, fr.W), np.uint8)
        img[80:100, 150:170] = 200
        mask = img > 0
        pts, ok = probes.product_rays()
        centre = (2.7, 1.3)
        val, m = probes.carry(img, mask, pts, ok, centre, 0.0)
        self.assertGreater(int(m.sum()), 10)
        self.assertTrue(np.all(val[m] > 100))
        # The carried pixels' floor points lie within the patch's floor footprint around the centre.
        half = 10 * probes.H_UR / probes.F_UR + 0.02
        d = pts[m] - np.asarray(centre)
        self.assertTrue(np.all(np.abs(d) <= half))

    def test_jpeg_keeps_a_flat_frame(self):
        import probes

        x = np.full((fr.H, fr.W), 90.0, np.float32)
        self.assertTrue(np.allclose(probes.jpeg(x, 30), 90.0, atol=1.0))

    def test_geometric_probes_move_labels_with_images(self):
        import probes

        a = np.arange(fr.H * fr.W).reshape(fr.H, fr.W)
        self.assertTrue((probes.geometric(a, [("vflip", "")]) == a[::-1]).all())
        self.assertTrue((probes.geometric(a, [("rot180", "")]) == a[::-1, ::-1]).all())
        self.assertTrue((probes.geometric(a, [("blur", "1")]) == a).all())


class Lens(unittest.TestCase):
    def test_equidistant_is_the_renderers_and_misses_the_briefs_vertical(self):
        import lens

        self.assertIn("pub const FOV_DEG: [f64; 3] = [102.0, 67.0, 120.0];", rust("code/crates/vigil-optics/src/camera.rs"))
        r = lens.report(320, 180, 102.0, 67.0)["equidistant"]
        self.assertAlmostEqual(r["hfov"], 102.0, places=3)
        self.assertAlmostEqual(r["vfov"], 57.4, delta=0.2)  # camera.rs: "≈57° V and ≈117° D"
        self.assertAlmostEqual(r["dfov"], 117.1, delta=0.3)

    def test_kb3_meets_horizontal_and_vertical_not_the_diagonal(self):
        import lens

        r = lens.report(320, 180, 102.0, 67.0)["kb3"]
        self.assertAlmostEqual(r["hfov"], 102.0, places=3)
        self.assertAlmostEqual(r["vfov"], 67.0, places=3)
        self.assertGreater(r["k"], 0.0)
        self.assertLess(r["dfov"], 120.0 - 5.0)  # the brief's 120° diagonal is not met by this mapping either

    def test_kb5_meets_all_three_with_an_s_shaped_mapping(self):
        import math

        import lens

        r = lens.report(320, 180, 102.0, 67.0, 120.0)["kb5"]
        for k, v in (("hfov", 102.0), ("vfov", 67.0), ("dfov", 120.0)):
            self.assertAlmostEqual(r[k], v, places=3)
        f, k1, k2 = r["f_px"], r["k1"], r["k2"]
        grid = [math.radians(60.0) * i / 600 for i in range(601)]  # 0 to the diagonal half-field
        slope = [lens.kb5_slope(f, k1, k2, t) for t in grid]
        self.assertTrue(all(s > 0 for s in slope))  # rising: a lens mapping
        top = max(range(len(slope)), key=slope.__getitem__)
        self.assertTrue(0 < top < len(slope) - 1)  # the slope rises, then falls: S-shaped
        self.assertGreater(slope[top], 1.5 * max(slope[0], slope[-1]))
        self.assertGreater(lens.kb5_turn(k1, k2), math.radians(60.0))


class Battery(unittest.TestCase):
    def test_arms_and_resumption(self):
        import argparse

        import battery

        work = os.environ.get("REALGAP_WORK")
        if not work:
            self.skipTest("REALGAP_WORK not set")
        with tempfile.TemporaryDirectory(dir=work) as d:
            a = argparse.Namespace(model=Path(d, "m.onnx"), dev=Path(d, "dev"), dev_fg=Path(d, "fg.npz"), sim=Path(d, "sim"), out=Path(d, "out"), threads=2, sim_sample=10, seed=1)
            arms = battery.arms(a)
            names = [x["name"] for x in arms]
            self.assertEqual(names[:2], ["real", "sim"])
            self.assertIn("real-reprojected", names)
            self.assertEqual(len(names), len(set(names)))
            real = arms[0]
            self.assertEqual(len(battery.commands(a, real)), 2)  # infer, attrib
            (a.out / "real").mkdir(parents=True)
            (a.out / "real" / "infer.npz").write_bytes(b"")
            (a.out / "real" / "attrib.json").write_text("{}")
            self.assertEqual(battery.commands(a, real), [])
            probe = next(x for x in arms if x["name"] == "sim-vflip")
            self.assertIn("vflip", battery.commands(a, probe)[0])

    def test_f1_from_outcomes(self):
        import battery

        self.assertAlmostEqual(battery.f1({"TP": 3, "FP, false person": 1, "FN, real person not marked": 1}), 0.75)
        self.assertIsNone(battery.f1({"TN": 4}))


if __name__ == "__main__":
    unittest.main()
