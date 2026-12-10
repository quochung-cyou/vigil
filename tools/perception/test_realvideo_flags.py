"""Self-test of M3's training flags, row R1 of the real-video plan
(docs/results/perception_realvideo_preregistration.md RV-B to RV-D, RV.1.4,
RV.1.5): perception/dataset.py's --people, --tone and --soft, and train.py's
--init, on synthetic splits and tiny CPU runs (no dataset, no GPU).

    REALGAP_WORK=<scratch dir> python -I -B -m unittest discover -s tools/perception -p test_realvideo_flags.py

Scratch goes to a temporary folder under REALGAP_WORK, else under the system's
temporary folder (TMPDIR). With RV_AGAINST=<another perception/dataset.py> (e.g.
main's before the flags) every flag off is also compared with that file's
samples. The GPU is hidden and torch keeps to 4 threads [D: the machine is
shared].
"""

import contextlib
import hashlib
import io
import os
import shutil
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

REPO = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(REPO / "perception"))

import torch  # noqa: E402

import dataset  # noqa: E402
import train  # noqa: E402
from vigil_net import build  # noqa: E402

_saved: dict = {}


def setUpModule():
    # Hidden before any CUDA query; restored after.
    _saved["cuda"] = os.environ.get("CUDA_VISIBLE_DEVICES")
    os.environ["CUDA_VISIBLE_DEVICES"] = ""
    _saved["threads"] = torch.get_num_threads()
    torch.set_num_threads(min(4, _saved["threads"]))


def tearDownModule():
    if _saved["cuda"] is None:
        os.environ.pop("CUDA_VISIBLE_DEVICES", None)
    else:
        os.environ["CUDA_VISIBLE_DEVICES"] = _saved["cuda"]
    torch.set_num_threads(_saved["threads"])


def scratch() -> tempfile.TemporaryDirectory:
    return tempfile.TemporaryDirectory(dir=os.environ.get("REALGAP_WORK"))


class TheLoadersFlags(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.tmp = scratch()
        d = Path(cls.tmp.name)
        cls.root = dataset.write_synthetic_split(d / "data")
        cls.bare = dataset.write_synthetic_split(d / "bare", instance=False)

    @classmethod
    def tearDownClass(cls):
        cls.tmp.cleanup()

    def test_each_flag_off_is_todays_sample_and_draws_bit_for_bit(self):
        self.assertEqual(dataset.check_rv_off(self.root), 5 * 2 * (9 + 9 + 3) + 3 * len(dataset._COINS))

    def test_every_flag_off_is_the_sample_of_the_dataset_py_named_by_rv_against(self):
        # RV_AGAINST: another perception/dataset.py, e.g. main's before the flags (the landing check).
        other = os.environ.get("RV_AGAINST")
        if not other:
            self.skipTest("RV_AGAINST not set")
        self.assertEqual(dataset.check_rv_against(self.root, other), 2 * (9 + 9 + 3) + 3 * len(dataset._COINS))

    def test_each_of_the_eight_settings_is_todays_with_its_steps_at_rv14s_places(self):
        self.assertEqual(dataset.check_rv_order(self.root), 8 * 2 * 9 + 3 * len(dataset._COINS))

    def test_people_rv1_changes_only_person_pixels_each_person_by_its_own_draw(self):
        dataset.check_rv_people(self.root)

    def test_soft_rv1_is_the_wider_blur_then_torchs_bilinear_down_and_up(self):
        dataset.check_rv_soft()

    def test_tone_rv1_is_a_rising_curve_then_the_gain_then_the_clip(self):
        dataset.check_rv_tone()

    def test_split_takes_the_flags_on_v2_training_only_and_reads_instances_only_for_people(self):
        dataset.check_rv_split(self.root, self.bare)

    def test_c2s_endpoints_sit_inside_their_outer_limits(self):
        dataset.check_rv_constants()

    def test_dataset_py_check_rv_runs_every_part_and_reports_them(self):
        # The parts are the tests above; here only the command line and check_rv's wiring, with the parts stubbed.
        parts = ("check_rv_constants", "check_rv_off", "check_rv_against", "check_rv_order", "check_rv_people", "check_rv_soft", "check_rv_tone", "check_rv_split")
        with scratch() as d, contextlib.ExitStack() as stack:
            mocks = {p: stack.enter_context(mock.patch.object(dataset, p, return_value=7)) for p in parts}
            buf = stack.enter_context(contextlib.redirect_stdout(io.StringIO()))
            dataset.cli(["--check-rv", d, "--against", "OTHER.py"])
            self.assertEqual(sorted(os.listdir(d)), [])
        for p, m in mocks.items():
            self.assertEqual(m.call_count, 1, p)
        self.assertEqual(mocks["check_rv_against"].call_args.args[1], "OTHER.py")
        self.assertRegex(buf.getvalue(), r"^check-rv: OK \(each flag off is today's: 7 samples and their draws, 7 against OTHER.py; the eight settings in RV.1.4's order: 7 samples;")
        with contextlib.redirect_stdout(io.StringIO()) as usage, self.assertRaises(SystemExit) as e:
            dataset.cli(["--check-rv"])
        self.assertEqual(e.exception.code, 2)
        self.assertIn("--check-rv WORK [--against DATASET_PY]", usage.getvalue())

    def test_the_synthetic_split_holds_two_one_and_no_people_by_instance(self):
        s = dataset.Split(self.root, "train", augment=True, v2=True, people="rv1")
        counts = [len(set(s.instance[i].ravel().tolist()) - {dataset.NO_INSTANCE}) for i in range(len(s))]
        self.assertEqual(counts, [2, 1, 0] * 3)
        for i in range(len(s)):
            self.assertTrue(((s.instance[i] != dataset.NO_INSTANCE) == (s.seg[i] == 3)).all())


def run_train(*args: str) -> str:
    """train.main() in this process with the given arguments; its printed lines."""
    buf = io.StringIO()
    with mock.patch.object(sys, "argv", ["train.py", *args]), contextlib.redirect_stdout(buf):
        train.main()
    return buf.getvalue()


def checkpoint(path: Path) -> dict:
    return torch.load(path, map_location="cpu")


def same_state(a: dict, b: dict) -> bool:
    return a.keys() == b.keys() and all(torch.equal(a[k], b[k]) for k in a)


def steady(curves: list) -> list:
    """Learning curves without their wall times."""
    return [{k: v for k, v in row.items() if k != "seconds"} for row in curves]


class TrainsInitAndResume(unittest.TestCase):
    """Tiny real runs: VigilNet2 on 4 synthetic frames, batch 2, CPU, in-process loader."""

    @classmethod
    def setUpClass(cls):
        cls.tmp = scratch()
        cls.d = Path(cls.tmp.name)
        cls.data = dataset.write_synthetic_split(cls.d / "data")
        cls.bases = {}
        for name, seed in (("scratch", 0), ("a", 1), ("b", 2)):
            # "scratch" is the weights train.py starts from: build() right after torch.manual_seed(0).
            torch.manual_seed(seed)
            p = cls.d / f"base-{name}.pt"
            torch.save({"model": build("v2").state_dict(), "epoch": 0, "val": {"miou": 0.0}, "arch": "v2"}, p)
            cls.bases[name] = p

    @classmethod
    def tearDownClass(cls):
        cls.tmp.cleanup()

    def common(self, out: Path, *extra: str) -> list:
        return ["--arch", "v2", "--data", str(self.data), "--out", str(out), "--cpu", "--limit", "4", "--batch", "2", "--workers", "0", *extra]

    def test_a_run_starts_from_last_pt_if_any_else_from_init_else_from_scratch(self):
        with scratch() as d:
            out = Path(d)
            self.assertEqual(train.start_from(out, None), "scratch")
            self.assertEqual(train.start_from(out, self.bases["a"]), "init")
            (out / "last.pt").write_bytes(b"")
            self.assertEqual(train.start_from(out, self.bases["a"]), "resume")
            self.assertEqual(train.start_from(out, None), "resume")

    def test_init_loads_the_bases_weights_only_and_records_its_sha256(self):
        torch.manual_seed(5)
        model = build("v2")
        self.assertFalse(same_state(model.state_dict(), checkpoint(self.bases["a"])["model"]))
        rec = train.load_init(model, self.bases["a"], "cpu")
        self.assertTrue(same_state(model.state_dict(), checkpoint(self.bases["a"])["model"]))
        self.assertEqual(rec, {"init": str(self.bases["a"]), "init_sha256": hashlib.sha256(self.bases["a"].read_bytes()).hexdigest()})

    def test_init_on_a_fresh_run_changes_its_starting_weights_and_nothing_else(self):
        runs = {}
        for name, extra in (("scratch", ()), ("init-scratch", ("--init", str(self.bases["scratch"]))), ("init-b", ("--init", str(self.bases["b"])))):
            out = self.d / f"fresh-{name}"
            log = run_train(*self.common(out, "--epochs", "1", *extra))
            runs[name] = (checkpoint(out / "last.pt"), log)
        s, i, b = runs["scratch"][0], runs["init-scratch"][0], runs["init-b"][0]
        self.assertNotIn("init", s)
        self.assertIn(f"init: weights of {self.bases['scratch']}", runs["init-scratch"][1])
        self.assertEqual(i["init_sha256"], hashlib.sha256(self.bases["scratch"].read_bytes()).hexdigest())
        # Loading the weights the scratch run starts from gives the scratch run: a fresh optimiser and schedule.
        self.assertTrue(same_state(s["model"], i["model"]))
        self.assertEqual(s["opt"]["state"].keys(), i["opt"]["state"].keys())
        self.assertTrue(all(same_state(s["opt"]["state"][k], i["opt"]["state"][k]) for k in s["opt"]["state"]))
        self.assertEqual(s["opt"]["param_groups"], i["opt"]["param_groups"])
        self.assertEqual(s["sched"], i["sched"])
        self.assertEqual(steady(s["curves"]), steady(i["curves"]))
        # Other weights start another run.
        self.assertFalse(same_state(s["model"], b["model"]))

    def test_a_run_stopped_after_epoch_0_and_resumed_with_init_continues_from_its_own_last_pt(self):
        first = self.d / "stopped"
        first.mkdir()
        (first / "STOP").write_text("stop after epoch 0\n")
        log = run_train(*self.common(first, "--epochs", "2", "--init", str(self.bases["a"])))
        self.assertIn("stopped after epoch 0", log)
        ck0 = checkpoint(first / "last.pt")
        self.assertEqual(ck0["epoch"], 0)
        sha_a = hashlib.sha256(self.bases["a"].read_bytes()).hexdigest()
        self.assertEqual(ck0["init_sha256"], sha_a)
        resumed = {}
        for name, extra in (("init-b", ("--init", str(self.bases["b"]))), ("plain", ())):
            out = self.d / f"resumed-{name}"
            shutil.copytree(first, out, ignore=shutil.ignore_patterns("STOP"))
            log = run_train(*self.common(out, "--epochs", "2", *extra))
            self.assertIn("resumed at epoch 1", log)
            resumed[name] = (checkpoint(out / "last.pt"), log)
        r, p = resumed["init-b"][0], resumed["plain"][0]
        self.assertIn(f"--init {self.bases['b']} ignored", resumed["init-b"][1])
        self.assertNotIn("init: weights", resumed["init-b"][1])
        # The resume under --init b is the resume without it, bit for bit: last.pt won.
        self.assertTrue(same_state(r["model"], p["model"]))
        self.assertEqual(r["sched"], p["sched"])
        self.assertEqual(steady(r["curves"]), steady(p["curves"]))
        self.assertEqual((r["epoch"], len(r["curves"])), (1, 2))
        self.assertEqual(steady(r["curves"][:1]), steady(ck0["curves"]))
        # The run's base stays a's, the one it started from.
        self.assertEqual((r["init"], r["init_sha256"]), (str(self.bases["a"]), sha_a))

    def test_the_flags_go_with_the_checkpoints_and_a_resume_under_others_is_refused(self):
        out = self.d / "flags"
        out.mkdir()
        (out / "STOP").write_text("stop after epoch 0\n")
        log = run_train(*self.common(out, "--epochs", "2", "--people", "rv1", "--tone", "rv1", "--soft", "rv1"))
        self.assertIn("augmentation flags: --people rv1  --tone rv1  --soft rv1", log)
        for name in ("last.pt", "best.pt"):
            ck = checkpoint(out / name)
            self.assertEqual({k: ck[k] for k in ("people", "tone", "soft")}, {"people": "rv1", "tone": "rv1", "soft": "rv1"})
        with self.assertRaises(SystemExit) as e:
            run_train(*self.common(out, "--epochs", "2", "--people", "rv1", "--tone", "rv1"))
        self.assertIn("--soft rv1, not off", str(e.exception))
        with self.assertRaises(SystemExit) as e:
            run_train(*self.common(out, "--epochs", "2", "--arch", "v1", "--people", "rv1"))
        self.assertIn("--arch v2 or f", str(e.exception))


if __name__ == "__main__":
    unittest.main()
