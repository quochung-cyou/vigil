"""Self-test of t1_batch.py: its checks, its plan and its manifest, with run_t1.py's steps
stood in for (no container, no dataset).

    python -I tools/recon/slam2d/test_t1_batch.py
"""

import argparse
import hashlib
import json
import os
import sys
import tempfile
import unittest
from unittest import mock

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import t1_batch as B  # noqa: E402


def write(path, data: bytes) -> str:
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "wb") as f:
        f.write(data)
    return hashlib.sha256(data).hexdigest()


class Batch(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = tmp.name
        self.data = os.path.join(self.root, "data")
        files = {}
        for f, body in (("c.clf", b"log c"), ("c.relations", b"rel c"), ("c-global.relations", b"global c"), ("k.clf", b"log k"), ("k.relations", b"rel k")):
            files[f] = {"sha256": write(os.path.join(self.data, f), body)}
        self.fetch = os.path.join(self.data, "FETCH.json")
        with open(self.fetch, "w") as fh:
            json.dump({"files": files}, fh)
        self.bin = os.path.join(self.root, "bin", "vigil_slam_log")
        self.bin_sha = write(self.bin, b"frozen")
        self.run = os.path.join(self.root, "run")
        self.logs = [f"c={self.data}/c.clf,{self.data}/c.relations,scores-global:{self.data}/c-global.relations", f"k={self.data}/k.clf,{self.data}/k.relations"]

    def args(self, *more):
        a = ["--run", self.run, "--set", "held-out", "--preregistration", "HEAD", "--slam-log-bin", self.bin, "--bin-sha256", self.bin_sha,
             "--fetch", self.fetch, "--scan-timing", "instant", "--half-extent-m", "300"]
        for l in self.logs:
            a += ["--log", l]
        return a + list(more)

    def test_parse_log(self):
        l = B.parse_log("c=/d/c.clf,/d/c.relations,scores-global:/d/g.relations")
        self.assertEqual((l["name"], l["log"], l["relations"], l["more"]), ("c", "/d/c.clf", "/d/c.relations", [("scores-global", "/d/g.relations")]))
        for bad in ("c", "c=/d/c.clf", "c=/d/c.clf,/d/r,/d/g", "c=/d/c.clf,/d/r,scores:/d/g", "c=/d/c.clf,/d/r,../x:/d/g"):
            with self.assertRaises(ValueError, msg=bad):
                B.parse_log(bad)

    def test_it_refuses_a_changed_input_binary_or_commit(self):
        logs = [B.parse_log(s) for s in self.logs]
        got = B.check_inputs(logs, self.fetch)
        self.assertEqual(len(got), 5)
        write(os.path.join(self.data, "k.relations"), b"edited")
        with self.assertRaises(SystemExit):
            B.check_inputs(logs, self.fetch)
        with self.assertRaises(SystemExit):
            B.check_binary(self.bin, "0" * 64)
        self.assertEqual(len(B.check_commit("HEAD")), 40)
        with self.assertRaises(SystemExit):
            B.check_commit("0123456789abcdef0123456789abcdef01234567")
        with self.assertRaises(SystemExit):
            B.main(self.args("--dry-run"))

    def test_the_plan_runs_every_system_once_in_order(self):
        a = argparse.Namespace(run=self.run, slam_log_bin=self.bin, scan_timing="instant", half_extent_m=300.0, rate=1.0, product_only=False)
        p = B.plan(B.parse_log(self.logs[0]), a)
        labels = [x[-1] for x in p]
        self.assertEqual(labels, ["product", "export", "bag", "cartographer", "slam_toolbox",
                                  "score-product", "score-cartographer", "score-slam_toolbox", "score-odometry",
                                  "product-c1", "bag-odom", "cartographer-odom", "score-product-c1", "score-cartographer-odom",
                                  "crosscheck-cartographer-tool", "crosscheck-relations-py",
                                  "score-product@scores-global", "score-cartographer@scores-global", "score-slam_toolbox@scores-global",
                                  "score-odometry@scores-global", "score-product-c1@scores-global", "score-cartographer-odom@scores-global"])
        self.assertEqual(len(set(labels)), len(labels))  # no step record overwrites another
        io = p[0]
        self.assertEqual((io[io.index("--scan-timing") + 1], io[io.index("--half-extent-m") + 1]), ("instant", "300.0"))
        g = p[-1]
        self.assertEqual((g[g.index("--relations") + 1], g[g.index("--scores-dir") + 1]), (f"{self.data}/c-global.relations", "scores-global"))
        a.product_only = True
        self.assertEqual([x[-1] for x in B.plan(B.parse_log(self.logs[1]), a)], ["product", "export", "score-product", "product-c1", "score-product-c1"])

    def test_beam_counts(self):
        ex = os.path.join(self.root, "e.jsonl")
        with open(ex, "w") as f:
            f.write(json.dumps({"kind": "header"}) + "\n")
            for n in (181, 180, 181, 181):
                f.write(json.dumps({"kind": "laser", "ranges": [1.0] * n}) + "\n")
            f.write(json.dumps({"kind": "odom", "pose": [0, 0, 0]}) + "\n")
        self.assertEqual(B.beam_counts(ex), {"180": 1, "181": 3})

    def test_a_failed_step_is_recorded_and_the_batch_goes_on(self):
        ran, tables = [], []

        def fake_step(argv):
            name, label = argv[argv.index("--name") + 1], argv[-1]
            ran.append((name, label))
            os.makedirs(os.path.join(self.run, "steps"), exist_ok=True)
            with open(os.path.join(self.run, "steps", f"{name}.{label}.json"), "w") as f:
                json.dump({"step": label}, f)
            if label == "export":
                ex = os.path.join(self.run, "export", f"{name}.export.jsonl")
                os.makedirs(os.path.dirname(ex), exist_ok=True)
                with open(ex, "w") as f:
                    f.write(json.dumps({"kind": "laser", "ranges": [1.0] * 180}) + "\n")
            if (name, label) == ("c", "cartographer"):
                raise SystemExit("cartographer failed (1); see log")
            return 0

        with mock.patch.object(B.run_t1, "main", fake_step), mock.patch.object(B.t1_verdict, "main", lambda argv: tables.append(argv) or 0):
            self.assertEqual(B.main(self.args()), 0)
        self.assertEqual(ran[0], ("c", "product"))
        self.assertIn(("c", "slam_toolbox"), ran)  # after the failed cartographer step
        self.assertEqual(ran[-1][0], "k")
        with open(os.path.join(self.run, "manifest.json")) as f:
            m = json.load(f)
        self.assertEqual((m["set"], len(m["preregistration_commit"]), m["slam_log_bin"]["sha256"], m["map_half_extent_m"]), ("held-out", 40, self.bin_sha, 300.0))
        self.assertEqual(len(m["inputs"]), 5)
        steps = {s["step"]: s for s in m["logs"]["c"]["steps"]}
        self.assertEqual((steps["cartographer"]["exit"], steps["slam_toolbox"]["exit"]), (1, 0))
        self.assertEqual(len(steps["product"]["record_sha256"]), 64)
        self.assertEqual(m["logs"]["c"]["laser_beam_counts"], {"180": 1})
        self.assertIn("finished_unix", m)
        # After each log: the gated table, and the ungated global one of the log that has it.
        dirs = [t[t.index("--scores-dir") + 1] for t in tables]
        self.assertEqual(dirs, ["scores", "scores-global", "scores", "scores-global"])
        last_gated = tables[2]
        self.assertEqual(last_gated[last_gated.index("--names") + 1], "c,k")
        self.assertEqual(tables[3][tables[3].index("--names") + 1], "c")
        self.assertEqual(tables[3][tables[3].index("--label") + 1], "held-out, scores-global (ungated)")
        # The further relations file's table decides nothing and says so; the gated one is plain.
        self.assertEqual(["--ungated" in t for t in tables], [False, True, False, True])
        # A whole set that decides nothing (--ungated): every table it writes says so.
        tables.clear()
        with mock.patch.object(B.run_t1, "main", fake_step), mock.patch.object(B.t1_verdict, "main", lambda argv: tables.append(argv) or 0):
            self.assertEqual(B.main(self.args("--tables", "--ungated")), 0)
        self.assertEqual(["--ungated" in t for t in tables], [True, True])
        self.assertEqual([t[t.index("--scores-dir") + 1] for t in tables], ["scores", "scores-global"])

        # A step the harness broke, run again: the earlier attempt is moved aside, kept, and
        # superseded in the manifest; the steps reading its output run again too.
        os.makedirs(os.path.join(self.run, "slam_toolbox", "ros-log-c-slam_toolbox"))
        write(os.path.join(self.run, "slam_toolbox", "c.slam_toolbox.log"), b"attempt 1")
        write(os.path.join(self.run, "slam_toolbox", "k.slam_toolbox.log"), b"another log")
        ran.clear()
        tables.clear()
        with self.assertRaises(SystemExit):
            B.main(self.args("--rerun", "c:slam_toolbox"))  # no --reason
        with mock.patch.object(B.run_t1, "main", fake_step), mock.patch.object(B.t1_verdict, "main", lambda argv: tables.append(argv) or 0):
            self.assertEqual(B.main(self.args("--rerun", "c:slam_toolbox", "--reason", "start-up check race")), 0)
        self.assertEqual(ran, [("c", "slam_toolbox"), ("c", "score-slam_toolbox"), ("c", "score-slam_toolbox@scores-global")])
        dest = os.path.join(self.run, "attempts", "1-c-slam_toolbox")
        with open(os.path.join(dest, "slam_toolbox", "c.slam_toolbox.log")) as f:
            self.assertEqual(f.read(), "attempt 1")
        self.assertTrue(os.path.isdir(os.path.join(dest, "slam_toolbox", "ros-log-c-slam_toolbox")))
        self.assertTrue(os.path.exists(os.path.join(dest, "steps", "c.slam_toolbox.json")))
        self.assertTrue(os.path.exists(os.path.join(self.run, "slam_toolbox", "k.slam_toolbox.log")))  # another log's: untouched
        with open(os.path.join(self.run, "manifest.json")) as f:
            m = json.load(f)
        self.assertEqual((m["reruns"][0]["rerun"], m["reruns"][0]["reason"]), (1, "start-up check race"))
        st = m["logs"]["c"]["steps"]
        self.assertEqual([s.get("superseded_by_rerun") for s in st if s["step"] == "slam_toolbox"], [1, None])
        self.assertEqual([s.get("rerun") for s in st if s["step"] == "slam_toolbox"], [None, 1])
        # The tables again: c and k gated, c's global.
        self.assertEqual([(t[t.index("--names") + 1], t[t.index("--scores-dir") + 1]) for t in tables], [("c,k", "scores"), ("c", "scores-global")])
        with self.assertRaises(SystemExit):
            B.main(self.args("--rerun", "c:nonsense", "--reason", "x"))

    def test_host_gate_waits_until_load_and_disk_allow(self):
        loads = iter([15.0, 12.0, 9.5])
        slept = []
        with mock.patch.object(B.os, "getloadavg", lambda: (next(loads), 0, 0)), \
                mock.patch.object(B.shutil, "disk_usage", lambda p: mock.Mock(free=238e9)):
            g = B.host_gate((10.0, 60.0), poll_s=60, sleep=slept.append)
        self.assertEqual((g["polls"], g["load_1min_at_start"], slept), (2, 9.5, [60, 60]))
        with mock.patch.object(B.os, "getloadavg", lambda: (1.0, 0, 0)), mock.patch.object(B.shutil, "disk_usage", lambda p: mock.Mock(free=50e9)):
            with self.assertRaises(StopIteration):  # disk below 60 GB: still waiting when the stand-in sleep gives up
                B.host_gate((10.0, 60.0), sleep=lambda s: (_ for _ in ()).throw(StopIteration))
        self.assertIsNone(B.host_gate(None))

    def test_an_interrupted_rerun_then_a_clean_one_and_the_check(self):
        ran, tables = [], []

        def fake_step(argv):
            name, label = argv[argv.index("--name") + 1], argv[-1]
            ran.append((name, label))
            os.makedirs(os.path.join(self.run, "steps"), exist_ok=True)
            with open(os.path.join(self.run, "steps", f"{name}.{label}.json"), "w") as f:
                json.dump({"step": label, "n": len(ran)}, f)
            return 0

        real_verdict = B.t1_verdict.main

        def fake_verdict(argv):  # a table file whose bytes follow the scores directory's content
            out = argv[argv.index("--out") + 1]
            d = os.path.join(argv[argv.index("--run") + 1], argv[argv.index("--scores-dir") + 1])
            with open(out, "w") as f:
                json.dump(sorted(os.listdir(d)) if os.path.isdir(d) else [], f)
            with open(argv[argv.index("--markdown") + 1], "w") as f:
                f.write("table\n")
            tables.append(argv)
            return 0

        self.assertIsNotNone(real_verdict)
        with mock.patch.object(B.run_t1, "main", fake_step), mock.patch.object(B.t1_verdict, "main", fake_verdict):
            self.assertEqual(B.main(self.args()), 0)
            # Rerun 1 is "interrupted": its entry exists, its run never finished (as a killed process leaves it).
            mpath = os.path.join(self.run, "manifest.json")
            with open(mpath) as f:
                m = json.load(f)
            m["reruns"] = [{"rerun": 1, "log": "c", "step": "slam_toolbox", "reason": "first", "moved_aside": [], "started_unix": 0}]
            B.write_json(mpath, m)
            write(os.path.join(self.run, "slam_toolbox", "c.slam_toolbox.log"), b"partial")
            self.assertEqual(B.main(self.args("--check", os.path.join(self.root, "check.json"))), 0)
            self.assertEqual(B.main(self.args("--rerun", "c:slam_toolbox", "--reason", "interrupted by an external SIGSTOP",
                                              "--previous-ended", "SIGKILL after docker stop", "--host-gate", "1000:0")), 0)
            with open(mpath) as f:
                m = json.load(f)
            r1, r2 = m["reruns"]
            self.assertEqual(r1["ended"], "SIGKILL after docker stop")
            self.assertIn("moved aside by rerun 2", r1["ended_unfinished"])
            self.assertEqual(r2["reason"], "interrupted by an external SIGSTOP")
            moved = {os.path.relpath(x[0], self.run): x[2] for x in r2["moved_aside"]}
            self.assertEqual(moved["slam_toolbox/c.slam_toolbox.log"], {".": hashlib.sha256(b"partial").hexdigest()})
            new = [s for s in m["logs"]["c"]["steps"] if s.get("rerun") == 2]
            self.assertTrue(all("host_gate" in s for s in new))
            # The check: records where they are now (moved ones included), tables made again.
            self.assertEqual(B.main(self.args("--check", os.path.join(self.root, "check.json"))), 0)
            with open(os.path.join(self.root, "check.json")) as f:
                c = json.load(f)
            self.assertTrue(c["ok"])
            self.assertTrue(any("attempts" in s["path"] for s in c["step_records"]))
            # --tables makes the tables again from the scores, runs no step, and records it.
            n_ran, n_tables = len(ran), len(tables)
            self.assertEqual(B.main(self.args("--tables")), 0)
            self.assertEqual((len(ran), len(tables) - n_tables), (n_ran, 2))
            with open(mpath) as f:
                self.assertEqual(len(json.load(f)["tables_remade"]), 1)
            with open(os.path.join(self.run, "steps", "k.bag.json"), "w") as f:
                f.write("edited")
            self.assertEqual(B.main(self.args("--check", os.path.join(self.root, "check.json"))), 1)
            with open(os.path.join(self.root, "check.json")) as f:
                self.assertEqual([s["step"] for s in json.load(f)["step_records"] if not s["same"]], ["bag"])

    def test_rerun_steps(self):
        a = argparse.Namespace(run=self.run, slam_log_bin=self.bin, scan_timing="instant", half_extent_m=300.0, rate=1.0, product_only=False)
        p = B.plan(B.parse_log(self.logs[0]), a)
        self.assertEqual([s[-1] for s in B.rerun_steps(p, "cartographer")],
                         ["cartographer", "score-cartographer", "crosscheck-cartographer-tool", "crosscheck-relations-py", "score-cartographer@scores-global"])
        self.assertEqual([s[-1] for s in B.rerun_steps(p, "crosscheck-cartographer-tool")], ["crosscheck-cartographer-tool"])
        self.assertEqual([s[-1] for s in B.rerun_steps(p, "product-c1")], ["product-c1", "score-product-c1", "score-product-c1@scores-global"])


if __name__ == "__main__":
    unittest.main()
