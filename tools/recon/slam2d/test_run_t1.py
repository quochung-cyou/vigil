"""Self-test of run_t1.py: the command lines it would run (nothing is run).

    python -I tools/recon/slam2d/test_run_t1.py
"""

import contextlib
import io
import json
import os
import sys
import tempfile
import unittest
from unittest import mock

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import run_t1 as T  # noqa: E402

LOG = "/srv/data/freiburg/aces.clf"


def mounts(cmd):
    return [cmd[i + 1] for i, a in enumerate(cmd) if a == "-v"]


class Commands(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.run = tmp.name
        self.io = {label: (cmd, d) for label, cmd, d in T.io_commands(LOG, self.run, "aces", "/bin/vigil_slam_log", 1.0)}

    def test_steps_in_order(self):
        self.assertEqual(list(self.io), ["product", "export", "bag", "cartographer", "slam_toolbox"])

    def test_every_container_is_named_offline_unprivileged_and_cpu_only(self):
        for label, (cmd, is_docker) in self.io.items():
            if not is_docker:
                continue
            self.assertEqual(cmd[:4], ["docker", "run", "--rm", "--name"])
            self.assertTrue(cmd[4].startswith("recon-slam2d-"), cmd[4])
            self.assertIn("--network", cmd)
            self.assertEqual(cmd[cmd.index("--network") + 1], "none")
            self.assertEqual(cmd[cmd.index("--cpus") + 1], "1")
            self.assertIn("CUDA_VISIBLE_DEVICES=", cmd)
            self.assertNotIn("--gpus", cmd)
            self.assertNotIn("--privileged", cmd)
            image = T.PRODUCT_IMAGE if label == "product" else T.IMAGE
            i = cmd.index(image)
            self.assertEqual(cmd[i + 1 : i + 4], ["nice", "-n", "19"])
        self.assertTrue(T.PRODUCT_IMAGE.startswith("ubuntu@sha256:"))  # pinned by digest

    def test_only_the_product_mounts_the_dataset_and_read_only(self):
        for label, (cmd, is_docker) in self.io.items():
            for m in mounts(cmd):
                host, ctr = m.split(":")[:2]
                if label != "product":
                    self.assertNotIn("/data/", host, f"{label} mounts the dataset")
                if ctr in ("/tools", "/build", "/export", "/data", "/opt/vigil/vigil_slam_log"):
                    self.assertTrue(m.endswith(":ro"), m)
            if label in ("cartographer", "slam_toolbox"):
                self.assertIn(f"{os.path.abspath(os.path.join(self.run, 'bags'))}:/bags:ro", mounts(cmd))

    def test_the_product_reads_the_log_through_the_read_only_mount(self):
        cmd, is_docker = self.io["product"]
        self.assertTrue(is_docker)
        self.assertIn("/srv/data/freiburg:/data:ro", mounts(cmd))
        self.assertIn("/bin/vigil_slam_log:/opt/vigil/vigil_slam_log:ro", mounts(cmd))
        self.assertEqual(cmd[cmd.index("--log") + 1], "/data/aces.clf")
        self.assertEqual(cmd[cmd.index("--out") + 1], "/out")
        self.assertIn(f"{os.path.abspath(os.path.join(self.run, 'product'))}:/out", mounts(cmd))
        exp, is_docker = self.io["export"]
        self.assertFalse(is_docker)
        self.assertEqual(exp[:3], ["nice", "-n", "19"])
        self.assertEqual(exp[exp.index("--log") + 1], LOG)
        # T1's input by default; the held-out reading and a map extent when given.
        self.assertEqual(cmd[cmd.index("--scan-timing") + 1], "c1")
        self.assertNotIn("--half-extent-m", cmd)
        held = dict((l, c) for l, c, _ in T.io_commands(LOG, self.run, "aces", "/bin/vigil_slam_log", 1.0, "instant", 350.0))["product"]
        self.assertEqual((held[held.index("--scan-timing") + 1], held[held.index("--half-extent-m") + 1]), ("instant", "350.0"))
        with self.assertRaises(ValueError):
            T.product_args("sick", None)

    def test_scores_use_the_preregistered_scorer(self):
        sc = T.score_commands("/srv/data/freiburg/aces.relations", self.run, "aces")
        self.assertEqual([s[0] for s in sc], ["score-product", "score-cartographer", "score-slam_toolbox", "score-odometry"])
        self.assertEqual(sc[3][1][sc[3][1].index("--trajectory") + 1], "odometry")
        for _, cmd, _ in sc:
            self.assertEqual(cmd[1], "-I")
            self.assertTrue(cmd[2].endswith("relations.py"))
            self.assertNotIn("--convention", cmd)  # the default: Kümmerle's ⊖, nearest + odometry
            self.assertIn("--log-export", cmd)
        # Another relations file of the same log (fr-clinic's global one) scores into its own
        # directory, under labels that never overwrite the gated step records; the ungated
        # variants can be scored there too.
        g = T.score_commands("/srv/r/fr-clinic-global.relations", self.run, "fr-clinic", "scores-global", ("product-c1", "cartographer-odom"))
        self.assertEqual([s[0] for s in g], ["score-product@scores-global", "score-cartographer@scores-global", "score-slam_toolbox@scores-global",
                                             "score-odometry@scores-global", "score-product-c1@scores-global", "score-cartographer-odom@scores-global"])
        for label, cmd, _ in g:
            self.assertEqual(os.path.dirname(cmd[cmd.index("--out") + 1]), os.path.join(self.run, "scores-global"))
            self.assertEqual(cmd[cmd.index("--log-export") + 1], os.path.join(self.run, "export", "fr-clinic.export.jsonl"))
        self.assertEqual(g[4][1][g[4][1].index("--trajectory") + 1], os.path.join(self.run, "product-c1", "fr-clinic.tum"))
        with self.assertRaises(SystemExit):
            T.main(["score", "--run", self.run, "--name", "x", "--relations", "/srv/r", "--scores-dir", "../elsewhere", "--dry-run"])
        self.assertEqual(T.main(["score", "--run", self.run, "--name", "x", "--relations", "/srv/r", "--scores-dir", "scores-global", "--extra", "product-c1", "--dry-run"]), 0)
        self.assertTrue(os.path.isdir(os.path.join(self.run, "scores-global")))

    def test_a_commented_relations_file_reaches_cartographers_tool_as_a_copy_without_comments(self):
        src = os.path.join(self.run, "in", "c.relations")
        os.makedirs(os.path.dirname(src))
        with open(src, "w") as f:
            f.write("# timestamp1 timestamp2 x y z roll pitch yaw\n1.0 2.0 0.5 0 0 0 0 0.1\n2.0 3.0 0.5 0 0 0 0 0.2\n")
        cc = T.crosscheck_commands(src, self.run, "c")
        self.assertEqual([l for l, _, _ in cc], ["crosscheck-relations-copy", "crosscheck-cartographer-tool", "crosscheck-relations-py"])
        copy = os.path.join(self.run, "relations-copy", "c.relations")
        self.assertIn(f"{os.path.dirname(copy)}:/relations:ro", mounts(cc[1][1]))
        py = cc[2][1]
        self.assertEqual(py[py.index("--relations") + 1], src)  # relations.py reads the original
        self.assertEqual(T.main(cc[0][1][3:]), 0)  # the copy step's own command line
        with open(copy) as f:
            self.assertEqual(f.read(), "1.0 2.0 0.5 0 0 0 0 0.1\n2.0 3.0 0.5 0 0 0 0 0.2\n")
        r = T.relations_copy(src, copy)
        self.assertEqual((r["comment_lines_dropped"], r["lines_kept"]), (1, 2))
        with open(src) as f:
            self.assertTrue(f.readline().startswith("#"))  # the original as it was

    def test_crosscheck_runs_cartographers_tool_and_its_convention(self):
        cc = dict((l, c) for l, c, _ in T.crosscheck_commands("/srv/data/freiburg/aces.relations", self.run, "aces"))
        tool = cc["crosscheck-cartographer-tool"]
        self.assertIn("/srv/data/freiburg:/relations:ro", mounts(tool))
        self.assertIn("-read_text_file_with_unix_timestamps", tool[-1])
        py = cc["crosscheck-relations-py"]
        self.assertEqual(py[py.index("--convention") + 1], "cartographer")
        self.assertEqual(py[py.index("--lookup") + 1], "interpolate")

    def test_variants_are_labelled_and_never_overwrite_the_gated_runs(self):
        v = {l: c for l, c, _ in T.variant_commands(LOG, "/srv/data/freiburg/aces.relations", self.run, "aces", "/bin/vigil_slam_log")}
        self.assertEqual(list(v), ["product-instant", "bag-odom", "cartographer-odom", "score-product-instant", "score-cartographer-odom"])
        cmd = v["product-instant"]
        self.assertEqual(cmd[cmd.index("--scan-timing") + 1], "instant")
        self.assertIn(f"{os.path.abspath(os.path.join(self.run, 'product-instant'))}:/out", mounts(v["product-instant"]))
        # Beside a gated instant run (the held-out logs), the C1 reading is the variant.
        h = {l: c for l, c, _ in T.variant_commands(LOG, "/srv/r", self.run, "killian", "/bin/vigil_slam_log", "instant", 400.0)}
        self.assertIn("product-c1", h)
        self.assertEqual(h["product-c1"][h["product-c1"].index("--scan-timing") + 1], "c1")
        self.assertEqual(h["product-c1"][h["product-c1"].index("--half-extent-m") + 1], "400.0")
        self.assertIn("--with-odom", v["bag-odom"][-1])
        self.assertTrue(v["cartographer-odom"][-1].endswith("cartographer_variants/pr2_use_odometry.lua"))
        for label, cmd in v.items():
            for m in mounts(cmd):
                self.assertNotRegex(m.split(":")[0], r"/(product|cartographer|bags)$", f"{label} mounts a gated run's directory")
            if label.startswith("score-"):
                self.assertTrue(cmd[cmd.index("--out") + 1].endswith(f"aces.{label[6:]}.json"))

    def test_a_repeat_reads_another_runs_bag_and_never_writes_it(self):
        other = "/srv/runs/heldout/bags"
        c = dict((l, cmd) for l, cmd, _ in T.io_commands(LOG, self.run, "fr-clinic", "/bin/vigil_slam_log", 1.0, "instant", 300.0,
                                                         bags_dir=other, build_dir="/srv/build-exporters"))
        self.assertNotIn("bag", c)
        for k in ("cartographer", "slam_toolbox"):
            self.assertIn(f"{other}:/bags:ro", mounts(c[k]))
            self.assertIn("/srv/build-exporters:/build:ro", mounts(c[k]))
        self.assertTrue(any(m.endswith(":/out") and "cartographer" in m and m.startswith(os.path.abspath(self.run)) for m in mounts(c["cartographer"])))
        self.assertIn("bag", dict((l, cmd) for l, cmd, _ in T.io_commands(LOG, self.run, "fr-clinic", "/bin/vigil_slam_log", 1.0)))
        sc = T.score_commands("/srv/r/fr-clinic.relations", self.run, "fr-clinic", export="/srv/runs/heldout/export/fr-clinic.export.jsonl")
        self.assertTrue(all(c[c.index("--log-export") + 1] == "/srv/runs/heldout/export/fr-clinic.export.jsonl" for _, c, _ in sc))

    def test_exec_runs_any_command_as_one_recorded_step(self):
        out = os.path.join(self.run, "where.txt")
        self.assertEqual(T.main(["exec", "--run", self.run, "--name", "bin", "--label", "probe", "--cwd", os.path.dirname(os.path.abspath(__file__)),
                                 "--env", "RECON_PROBE=1", "--", sys.executable, "-c",
                                 f"import os; open({out!r}, 'w').write(os.getcwd() + ' ' + os.environ['RECON_PROBE'])"]), 0)
        with open(out) as f:
            self.assertEqual(f.read(), f"{os.path.dirname(os.path.abspath(__file__))} 1")
        with open(os.path.join(self.run, "steps", "bin.probe.json")) as f:
            rec = json.load(f)
        self.assertEqual((rec["exit_status"], rec["env"], rec["cwd"]), (0, {"RECON_PROBE": "1"}, os.path.dirname(os.path.abspath(__file__))))
        self.assertIn("head", rec["code"])
        with self.assertRaises(SystemExit):
            T.main(["exec", "--run", self.run, "--name", "bin", "--label", "x"])  # no command
        with self.assertRaises(SystemExit):
            T.main(["exec", "--run", self.run, "--name", "bin", "--label", "fails", "--", sys.executable, "-c", "raise SystemExit(3)"])

    def test_a_gated_step_waits_for_the_host_and_records_it(self):
        self.assertEqual(T.parse_gate("10:60"), (10.0, 60.0))
        self.assertIsNone(T.parse_gate(None))
        loads = [20.8, 9.1]
        with mock.patch.object(T.os, "getloadavg", lambda: (loads.pop(0) if len(loads) > 1 else loads[0], 0.0, 0.0)), \
                mock.patch.object(T.shutil, "disk_usage", lambda p: mock.Mock(free=194e9)), mock.patch.object(T.time, "sleep", lambda s: None):
            T.step(self.run, "aces", "gated", [sys.executable, "-c", "print('ok')"], gate=(10.0, 60.0))
        with open(os.path.join(self.run, "steps", "aces.gated.json")) as f:
            g = json.load(f)["host_gate"]
        self.assertEqual((g["polls"], g["load_1min_at_start"], g["load_below"]), (1, 9.1, 10.0))

    def test_a_step_is_recorded_with_the_shared_host_facts(self):
        T.step(self.run, "aces", "probe", [sys.executable, "-c", "print('hello')"])
        with open(os.path.join(self.run, "steps", "aces.probe.json")) as f:
            rec = json.load(f)
        for k in ("command", "code", "programs_sha256", "host", "load_average_1_5_15_start", "load_average_1_5_15_end", "wall_seconds", "exit_status"):
            self.assertIn(k, rec)
        self.assertEqual(rec["exit_status"], 0)
        self.assertEqual(rec["host"]["logical_cpus"], os.cpu_count())
        # The program it ran, by sha256; the checkout asked about is its work tree's root
        # (host.code_state answers "unknown" for any other directory).
        self.assertEqual(len(rec["programs_sha256"][sys.executable]), 64)
        self.assertEqual(len(rec["code"]["head"]), 40, rec["code"])
        with open(rec["log"]) as f:
            self.assertEqual(f.read().strip(), "hello")
        with self.assertRaises(SystemExit):
            T.step(self.run, "aces", "fails", [sys.executable, "-c", "raise SystemExit(3)"])
        with open(os.path.join(self.run, "steps", "aces.fails.json")) as f:
            self.assertEqual(json.load(f)["exit_status"], 3)

    def test_dry_run(self):
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            self.assertEqual(T.main(["io", "--log", LOG, "--run", self.run, "--name", "aces", "--dry-run", "--only", "product,bag"]), 0)
        lines = out.getvalue().splitlines()
        self.assertEqual(len(lines), 2)
        self.assertIn("aces product:", lines[0])
        self.assertFalse(os.path.exists(os.path.join(self.run, "steps")))


if __name__ == "__main__":
    unittest.main()
