"""Self-test of home_clips.py (`tools/optics/home_clips.py --check`)."""
from __future__ import annotations

import os
import tempfile
import unittest
from pathlib import Path

import home_clips as hc


def frame(t: float, state: str, people: int = 1) -> dict:
    return {"t": t, "residentState": state, "people": [{}] * people}


class Moments(unittest.TestCase):
    def test_the_first_fall_comes_before_any_bed_exit(self):
        frames = [frame(1.0, "LyingInBed"), frame(2.0, "SittingOnBedEdge"), frame(3.0, "LyingOnFloor"), frame(4.0, "SittingOnFloor")]
        self.assertEqual(hc.first_moment(frames), ("fall", 3.0))

    def test_without_a_fall_the_first_bed_exit(self):
        frames = [frame(1.0, "LyingInBed"), frame(2.0, "SittingOnBedEdge"), frame(5.0, "SittingOnBedEdge")]
        self.assertEqual(hc.first_moment(frames), ("bed exit", 2.0))
        self.assertIsNone(hc.first_moment([frame(1.0, "LyingInBed")]))

    def test_only_a_fall_gets_a_hero_clip_over_the_loop(self):
        self.assertEqual(hc.hero_spec(("fall", 148.4), 8.0, 14.0, "1152x648"), "hero:140.4:162.4:ir:1152x648")
        self.assertIsNone(hc.hero_spec(("bed exit", 218.0), 8.0, 14.0, "1152x648"))
        self.assertIsNone(hc.hero_spec(None, 8.0, 14.0, "1152x648"))


class CameraSize(unittest.TestCase):
    def test_it_is_the_array_over_the_binning(self):
        text = "pub const NATIVE_SIZE_PX: [u32; 2] = [4608, 2592];\npub const BINNING: u32 = 4;\n"
        self.assertEqual(hc.camera_size(text), "1152x648")
        with self.assertRaises(ValueError):
            hc.camera_size("pub const BINNING: u32 = 4;")

    def test_the_renderer_states_it(self):
        w, h = (int(v) for v in hc.camera_size(hc.CAMERA_RS.read_text(encoding="utf-8")).split("x"))
        self.assertEqual(w * 9, h * 16)


class LoopConstants(unittest.TestCase):
    def test_they_are_read_from_the_page(self):
        text = "export const LOOP_LEAD_S = 8;\nexport const LOOP_TAIL_S = 14.5;\n"
        self.assertEqual(hc.loop_constants(text), (8.0, 14.5))
        with self.assertRaises(ValueError):
            hc.loop_constants("export const LOOP_LEAD_S = 8;")

    def test_the_page_itself_states_them(self):
        lead, tail = hc.loop_constants(hc.PERCEPTION_VIEW.read_text(encoding="utf-8"))
        self.assertGreater(lead, 0)
        self.assertGreater(tail, 0)


class Coverage(unittest.TestCase):
    STREAM = {
        "clips": [
            {"t0": 58.5, "durationS": 70.1, "channels": {"ir": {}}},
            {"t0": 140.4, "durationS": 22.1, "channels": {"ir": {}}},
            {"t0": 300.0, "durationS": 50.0, "channels": {"seg": {}}},
        ]
    }

    def test_a_window_inside_one_ir_clip_is_covered(self):
        self.assertTrue(hc.covered(self.STREAM, 140.4, 162.4))
        self.assertTrue(hc.covered(self.STREAM, 60.0, 128.5))

    def test_a_window_across_a_gap_or_in_a_clip_without_ir_is_not(self):
        self.assertFalse(hc.covered(self.STREAM, 120.0, 150.0))
        self.assertFalse(hc.covered(self.STREAM, 310.0, 320.0))


class Provenance(unittest.TestCase):
    def test_the_recorded_command_holds_only_paths_relative_to_code(self):
        args = hc.provenance_args("wing_night_apt-1")
        self.assertIn("../web/public/recordings/wing_night_apt-1.json.gz", args)
        self.assertIn("../web/public/renders/stream/wing_night_apt-1", args)
        self.assertFalse(any(a.startswith("/") for a in args), args)
        for p in (a for a in args if a.startswith("../")):
            self.assertTrue((hc.ROOT / "code" / p).resolve().is_relative_to(hc.ROOT), p)

    def test_the_spot_check_renders_from_the_runs_plain_recordings(self):
        args = hc.spot_args("wing_night_apt-1", Path("/r/runs"), Path("/r/frames/apt-1"), Path("/ff/ffmpeg"))
        at = lambda flag: args[args.index(flag) + 1]  # noqa: E731
        self.assertEqual(at("--sources"), "/r/runs")
        self.assertEqual(at("--frames-dir"), "/r/frames/apt-1")
        self.assertEqual(at("--ffmpeg"), "/ff/ffmpeg")
        for flag in ("--check", "--full", "--spot"):
            self.assertIn(flag, args)
        self.assertNotIn("--write-provenance", args)
        self.assertEqual(at("--out"), "../web/public/renders/stream/wing_night_apt-1")


class Runs(unittest.TestCase):
    def test_apartment_recordings_without_their_perception_files(self):
        with tempfile.TemporaryDirectory() as d:
            for n in ["wing_night_apt-1.json", "wing_night_apt-1_perception.json", "wing_night_apt-1_perception_timing.json",
                      "wing_night_apt-10.json", "wing_night.json"]:
                (Path(d) / n).write_text("{}")
            self.assertEqual([p.name for p in hc.apartment_runs(Path(d))], ["wing_night_apt-1.json", "wing_night_apt-10.json"])

    def test_a_relative_dir_names_the_same_files_from_code(self):
        """vigil_render runs in code/: the recordings, the spot check's sources and the frames it
        is handed are the files a relative --runs DIR and --frames DIR name from where the tool ran."""
        here = os.getcwd()
        with tempfile.TemporaryDirectory() as d:
            (Path(d) / "night").mkdir()
            (Path(d) / "night/wing_night_apt-1.json").write_text("{}")
            try:
                os.chdir(d)
                a = hc.parser().parse_args(["--runs", "night", "--frames", "frames"])
            finally:
                os.chdir(here)
            base = Path(d).resolve()
            self.assertEqual((a.runs, a.frames), (base / "night", base / "frames"))
            [plain] = hc.apartment_runs(a.runs)
            code = hc.ROOT / "code"
            self.assertTrue((code / str(plain)).is_file(), plain)
            args = hc.spot_args(plain.stem, a.runs, a.frames / "apt-1", Path("/ff/ffmpeg"))
            at = lambda flag: args[args.index(flag) + 1]  # noqa: E731
            self.assertEqual(code / at("--sources"), base / "night")
            self.assertEqual(code / at("--frames-dir"), base / "frames/apt-1")
        # The default frames folder is the tree's, whatever the directory.
        self.assertEqual(hc.parser().parse_args(["--runs", "x"]).frames, hc.ROOT / "code/target/home-clips-frames")

    def test_a_program_with_a_slash_is_resolved_from_here_and_a_bare_name_is_looked_up(self):
        """--vigil-render and --ffmpeg (and $FFMPEG, the default) with a "/" name the file from
        where the tool ran, as vigil_render in code/ and the subprocess see it; a bare name is
        passed as it is, for PATH."""
        here = os.getcwd()
        with tempfile.TemporaryDirectory() as d:
            try:
                os.chdir(d)
                rel = hc.parser().parse_args(["--runs", "x", "--vigil-render", "bin/vigil_render", "--ffmpeg", "./ff/ffmpeg"])
            finally:
                os.chdir(here)
            base = Path(d).resolve()
            self.assertEqual((rel.vigil_render, rel.ffmpeg), (base / "bin/vigil_render", base / "ff/ffmpeg"))
            self.assertEqual(hc.vigil_render(rel), [str(base / "bin/vigil_render")])
        bare = hc.parser().parse_args(["--runs", "x", "--vigil-render", "vigil_render", "--ffmpeg", "ffmpeg"])
        self.assertEqual((str(bare.vigil_render), str(bare.ffmpeg)), ("vigil_render", "ffmpeg"))
        self.assertEqual(hc.vigil_render(bare), ["vigil_render"])
        self.assertEqual(hc.parser().parse_args(["--runs", "x"]).ffmpeg, hc.program_from_here(hc.DEFAULT_FFMPEG))


if __name__ == "__main__":
    unittest.main()
