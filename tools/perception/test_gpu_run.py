"""Self-test of gpu_run.py, with a fake nvidia-smi and fake training commands
(no GPU): python3 tools/perception/gpu_run.py --check."""

import json
import subprocess
import sys
import tempfile
import textwrap
import unittest
from pathlib import Path
from types import SimpleNamespace

import gpu_run

sys.path.append(str(Path(__file__).resolve().parents[1] / "provenance"))  # git_env: a test repository's git (#205)
import git_env  # noqa: E402

FAKE_SMI = textwrap.dedent(
    """\
    #!{py}
    import sys
    from pathlib import Path
    d = Path({d!r})
    if any(a.startswith("--query-compute-apps") for a in sys.argv):
        print("4242, 3000")
        sys.exit(0)
    # Free MiB: the next value of free.txt's list (the last one repeats).
    vals = (d / "free.txt").read_text().split()
    k = int((d / "calls.txt").read_text()) if (d / "calls.txt").exists() else 0
    (d / "calls.txt").write_text(str(k + 1))
    print(f"0, {{vals[min(k, len(vals) - 1)]}}")
    """
)


class GpuRun(unittest.TestCase):
    def setUp(self):
        git_env.own_repo(self)  # neither its git nor gpu_run.py's in the tree inherits a GIT_DIR (#205)
        self.tmp = tempfile.TemporaryDirectory()
        self.d = Path(self.tmp.name)
        smi = self.d / "nvidia-smi"
        smi.write_text(FAKE_SMI.format(py=sys.executable, d=str(self.d)))
        smi.chmod(0o755)
        self.saved = (gpu_run.SMI, gpu_run.xid_since)
        gpu_run.SMI = str(smi)
        gpu_run.xid_since = lambda t0: "(test: no journal read)"
        self.tree = self.d / "tree"
        self.tree.mkdir()
        for c in (["git", "init", "-q"], ["git", "-c", "user.email=t@t", "-c", "user.name=t", "commit", "-q", "--allow-empty", "-m", "t"]):
            subprocess.run(c, cwd=self.tree, check=True)
        (self.tree / "f.txt").write_text("x")
        subprocess.run(["git", "add", "f.txt"], cwd=self.tree, check=True)
        subprocess.run(["git", "-c", "user.email=t@t", "-c", "user.name=t", "commit", "-q", "-m", "f"], cwd=self.tree, check=True)
        self.free("50000")

    def tearDown(self):
        gpu_run.SMI, gpu_run.xid_since = self.saved
        self.tmp.cleanup()

    def free(self, values: str):
        (self.d / "free.txt").write_text(values)

    def args(self, code: str, **kw):
        out = self.d / "run"
        base = dict(out=out, tree=self.tree, peak_gib=10.0, gpu=0, headroom_gib=4.0, min_free_gib=2.0,
                    epoch_timeout_s=0.0, poll_s=0.1, resumes=1, cmd=[sys.executable, "-c", code, str(out)])
        base.update(kw)
        return SimpleNamespace(**base)

    def status(self):
        return json.loads((self.d / "run" / "status.json").read_text())

    def incidents(self):
        p = self.d / "run" / "incidents.jsonl"
        return [json.loads(l) for l in p.read_text().splitlines()] if p.exists() else []

    def test_parsers(self):
        self.assertTrue(gpu_run.fits(10, 4, 20000))
        self.assertFalse(gpu_run.fits(10, 4, 14000))
        self.assertEqual(gpu_run.last_epoch("x\nepoch  0  train\nepoch 12  train 1.0\n"), 12)
        self.assertIsNone(gpu_run.last_epoch("arch f  train 16000\n"))
        self.assertEqual(gpu_run.free_mib(0), 50000)
        self.assertEqual(gpu_run.compute_apps(), [{"pid": 4242, "usedMiB": 3000}])

    def test_a_clean_run_is_done(self):
        rc = gpu_run.run(self.args("print('epoch 0'); print('epoch 1')"))
        self.assertEqual((rc, self.status()["outcome"], self.status()["lastEpoch"]), (0, "done", 1))
        launch = json.loads((self.d / "run" / "launch.json").read_text())
        self.assertEqual((launch["freeMiB"], launch["computeApps"][0]["pid"], launch["dirtyTracked"]), (50000, 4242, []))
        self.assertEqual(len(launch["commit"]), 40)

    def test_too_little_vram_is_refused(self):
        self.free("14000")
        rc = gpu_run.run(self.args("print('epoch 0')"))
        self.assertEqual((rc, self.status()["outcome"]), (2, "refused"))
        self.assertFalse((self.d / "run" / "train.log").exists(), "nothing was launched")

    def test_a_changed_tracked_file_is_refused(self):
        (self.tree / "f.txt").write_text("changed")
        rc = gpu_run.run(self.args("print('epoch 0')"))
        self.assertEqual((rc, self.status()["outcome"]), (2, "refused"))

    def test_an_export_tree_runs_by_its_provenance(self):
        (self.tree / "f.txt").write_text("changed")  # an export tree's state is not read
        p = "08c650b644666b84ed5a4628a05d5e7e7f9780c0+" + "75b351227862459a02907414b047d243567fb0c7e5e99779baba086edd275130"
        rc = gpu_run.run(self.args("print('epoch 0')", provenance=p))
        self.assertEqual((rc, self.status()["outcome"]), (0, "done"))
        launch = json.loads((self.d / "run" / "launch.json").read_text())
        self.assertEqual((launch["commit"], launch["provenance"], launch["dirtyTracked"]), (p, "an export tree: " + p, []))

    def test_a_malformed_provenance_is_refused(self):
        rc = gpu_run.run(self.args("print('epoch 0')", provenance="08c650b6+75b35122"))
        self.assertEqual((rc, self.status()["outcome"]), (2, "refused"))
        self.assertFalse((self.d / "run" / "train.log").exists(), "nothing was launched")

    def test_a_bounded_wait_launches_once_the_vram_fits(self):
        self.free("14000 14000 50000")
        rc = gpu_run.run(self.args("print('epoch 0')", wait_s=5.0, wait_poll_s=0.1))
        self.assertEqual((rc, self.status()["outcome"]), (0, "done"))
        launch = json.loads((self.d / "run" / "launch.json").read_text())
        self.assertEqual([r["freeMiB"] for r in launch["readings"]], [14000, 14000, 50000])

    def test_a_bounded_wait_refuses_at_its_bound(self):
        self.free("14000")
        rc = gpu_run.run(self.args("print('epoch 0')", wait_s=0.35, wait_poll_s=0.1))
        self.assertEqual((rc, self.status()["outcome"]), (2, "refused"))
        # No sleep starts past the bound, so the wait ends within one poll's
        # work of it; each poll runs the fake nvidia-smi twice as subprocesses,
        # which at idle class on a loaded machine takes up to a few tenths of a
        # second, hence 1 s of slack and at least the first poll's reading (the
        # first check, at once, always fits a 0.1 s sleep in 0.35 s), not a
        # wall-clock count of polls.
        self.assertLessEqual(self.status()["waitedS"], 0.35 + 1.0)
        self.assertGreaterEqual(self.status()["readings"], 2)
        self.assertFalse((self.d / "run" / "train.log").exists(), "nothing was launched")

    def test_a_hang_is_stopped_resumed_once_then_failed(self):
        code = "import time; print('epoch 0', flush=True); time.sleep(60)"
        rc = gpu_run.run(self.args(code, epoch_timeout_s=0.5))
        self.assertEqual((rc, self.status()["outcome"]), (4, "failed"))
        faults = [i for i in self.incidents() if i["kind"] == "fault"]
        self.assertEqual(len(faults), 2, "the first hang, then the resume's")
        self.assertTrue(all("no new epoch line" in f["fault"] and f["xid"] for f in faults))

    def test_a_fault_then_a_good_resume_is_done(self):
        code = textwrap.dedent(
            """\
            import sys
            from pathlib import Path
            m = Path(sys.argv[1]) / "tried"
            if not m.exists():
                m.write_text("1"); print("CUDA error: an illegal memory access", flush=True); sys.exit(1)
            print("epoch 0"); print("epoch 1")
            """
        )
        rc = gpu_run.run(self.args(code))
        self.assertEqual((rc, self.status()["outcome"]), (0, "done"))
        self.assertEqual([i["fault"] for i in self.incidents()], ["exit code 1"])

    def test_low_vram_asks_for_a_clean_stop_and_does_not_resume(self):
        self.free("50000 50000 1000")
        code = textwrap.dedent(
            """\
            import sys, time
            from pathlib import Path
            stop = Path(sys.argv[1]) / "STOP"
            for e in range(1000):
                print(f"epoch {e}", flush=True)
                if stop.exists():
                    print("stopped after epoch", e); sys.exit(0)
                time.sleep(0.05)
            """
        )
        rc = gpu_run.run(self.args(code))
        self.assertEqual((rc, self.status()["outcome"]), (3, "stopped-vram"))
        self.assertTrue((self.d / "run" / "STOP").exists())
        self.assertEqual([i["kind"] for i in self.incidents()], ["vram floor"])


if __name__ == "__main__":
    unittest.main()
