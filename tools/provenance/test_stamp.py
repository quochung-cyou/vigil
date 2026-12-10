"""The stamp helper (ledger N-29) against stamp_vectors.json, the rules written once: stamp.py and
stamp.sh run every vector here (code/crates/vigil-provenance/tests/vectors.rs runs them in Rust),
and stamp.sh's checkout checks run on a real temporary git checkout. check.py --check runs this
file (test_*.py), so the gate does; so do stamp.py --check and stamp.sh --check."""

from __future__ import annotations

import argparse
import json
import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import stamp  # noqa: E402

VECTORS = json.loads((HERE / "stamp_vectors.json").read_text())
STAMP_SH = HERE / "stamp.sh"


def _clean_env(**extra: str) -> dict[str, str]:
    """The process environment without VIGIL_COMMIT or any GIT_* variable, plus `extra`."""
    env = {k: v for k, v in os.environ.items() if k != stamp.ENV and not k.startswith("GIT_")}
    env.update(extra)
    return env


def build_fixture(base: Path, spec: dict) -> tuple[Path, Path]:
    """The vectors' fixture tree under `base`: (its root, `base` holding the outside files)."""
    root = base / "tree"
    root.mkdir()
    for files, where in ((spec["files"], root), (spec["outside"], base)):
        for rel, content in files.items():
            p = where / rel
            p.parent.mkdir(parents=True, exist_ok=True)
            p.write_text(content)
    for rel, target in spec["symlinks"].items():
        (root / rel).symlink_to(target)
    return root.resolve(), base.resolve()


class Vectors(unittest.TestCase):
    """stamp.py against every vector."""

    def test_the_tree_root_is_this_files_tree(self):
        self.assertTrue((stamp.TREE_ROOT / "tools/provenance/stamp.py").is_file())
        self.assertTrue((stamp.TREE_ROOT / "code/crates/vigil-provenance/Cargo.toml").is_file())

    def test_stamps(self):
        self.assertGreaterEqual(len(VECTORS["stamp"]), 20)
        for case in VECTORS["stamp"]:
            with self.subTest(case["name"]):
                env = {} if case["env"] is None else {stamp.ENV: case["env"]}
                if "refused" in case:
                    with self.assertRaises(stamp.StampError) as cm:
                        stamp.stamp(case["commit"], case["draft"], env=env)
                    self.assertIn(case["refused"], str(cm.exception))
                else:
                    self.assertEqual(stamp.stamp(case["commit"], case["draft"], env=env), case["stamp"])

    def test_inputs(self):
        with tempfile.TemporaryDirectory() as tmp:
            root, _ = build_fixture(Path(tmp), VECTORS["fixture"])
            for case in VECTORS["inputs"]:
                with self.subTest(case["name"]):
                    paths = [root / p for p in case["paths"]]
                    if "refused" in case:
                        with self.assertRaises(stamp.StampError) as cm:
                            stamp.inputs(paths, root=root)
                        self.assertIn(case["refused"], str(cm.exception))
                    else:
                        got = stamp.inputs(paths, root=root)
                        self.assertEqual(got, case["inputs"])
                        self.assertEqual(list(got), sorted(got))

    def test_commands(self):
        with tempfile.TemporaryDirectory() as tmp:
            root, out = build_fixture(Path(tmp), VECTORS["fixture"])
            for case in VECTORS["command"]:
                with self.subTest(case["name"]):
                    argv = [a.replace("{root}", str(root)).replace("{out}", str(out)) for a in case["argv"]]
                    got = stamp.recorded_command(argv, root=root, cwd=root / case["cwd"])
                    self.assertEqual(got, case["command"])

    def test_a_path_word_alone(self):
        """recorded_path keeps each word of a command vector after the program's, a flag's =value
        too, as recorded_command does: the same rule, not a copy of it."""
        with tempfile.TemporaryDirectory() as tmp:
            root, out = build_fixture(Path(tmp), VECTORS["fixture"])
            for case in VECTORS["command"]:
                with self.subTest(case["name"]):
                    argv = [a.replace("{root}", str(root)).replace("{out}", str(out)) for a in case["argv"]]
                    kept = case["command"].split(" ")[1:]
                    for given, want in zip(argv[1:], kept, strict=True):
                        if given.startswith("-"):
                            _, sep, value = given.partition("=")
                            if not sep:
                                continue
                            given, want = value, want.partition("=")[2]
                        self.assertEqual(stamp.recorded_path(given, root=root, cwd=root / case["cwd"]), want)

    def test_arguments(self):
        ap = argparse.ArgumentParser()
        stamp.add_arguments(ap)
        sha = "0123456789abcdef0123456789abcdef01234567"
        self.assertEqual(stamp.from_args(ap.parse_args(["--commit", sha]), env={}), {"commit": sha})
        self.assertEqual(stamp.from_args(ap.parse_args(["--draft"]), env={stamp.ENV: sha}), {"draft": True})
        with self.assertRaises(stamp.StampError):
            stamp.from_args(ap.parse_args([]), env={})


def _sh(*args: str, env: dict[str, str], cwd: Path | None = None) -> subprocess.CompletedProcess:
    return subprocess.run(["bash", str(STAMP_SH), *args], env=env, cwd=cwd, capture_output=True, text=True)


class ShellVectors(unittest.TestCase):
    """stamp.sh against the stamp vectors, run and sourced."""

    def test_stamps(self):
        for case in VECTORS["stamp"]:
            with self.subTest(case["name"]):
                args = (["--commit", case["commit"]] if case["commit"] is not None else []) + (
                    ["--draft"] if case["draft"] else [])
                env = _clean_env() if case["env"] is None else _clean_env(**{stamp.ENV: case["env"]})
                r = _sh("stamp", *args, env=env)
                if "refused" in case:
                    self.assertNotEqual(r.returncode, 0, r.stdout)
                    self.assertEqual(r.stdout, "")
                    self.assertIn(case["refused"], r.stderr)
                else:
                    self.assertEqual(r.returncode, 0, r.stderr)
                    self.assertEqual(json.loads(r.stdout), case["stamp"])

    def test_commit_alone(self):
        sha = "0123456789abcdef0123456789abcdef01234567"
        r = _sh("commit", env=_clean_env(**{stamp.ENV: sha}))
        self.assertEqual((r.returncode, r.stdout), (0, sha + "\n"), r.stderr)
        for env, why in ((_clean_env(), "no commit"), (_clean_env(**{stamp.ENV: sha + "+wip"}), "full commit id")):
            r = _sh("commit", env=env)
            self.assertNotEqual(r.returncode, 0)
            self.assertIn(why, r.stderr)

    def test_sourced_under_set_u(self):
        """A caller with set -euo pipefail sources it and gets a refusal, not an unbound-variable abort."""
        script = 'set -euo pipefail; source "$1"; vigil_stamp --draft; if ! vigil_commit; then echo refused; fi'
        r = subprocess.run(["bash", "-c", script, "bash", str(STAMP_SH)], env=_clean_env(), capture_output=True, text=True)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(r.stdout, '{"draft":true}\nrefused\n')
        self.assertIn("no commit", r.stderr)


class Checkout(unittest.TestCase):
    """stamp.sh from-checkout and unchanged on a real temporary checkout, the one place a stamp asks git."""

    def setUp(self):
        self.assertIsNotNone(shutil.which("git"), "git is needed to test the checkout checks")
        self._tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self._tmp.cleanup)
        self.tmp = Path(self._tmp.name).resolve()
        # No user or system git configuration (hooks, signing, templates) reaches the test repository.
        self.env = _clean_env(GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1",
                              GIT_AUTHOR_NAME="stamp test", GIT_AUTHOR_EMAIL="stamp@test.invalid",
                              GIT_COMMITTER_NAME="stamp test", GIT_COMMITTER_EMAIL="stamp@test.invalid")
        self.repo = self.tmp / "repo"
        self.repo.mkdir()
        self.git("init", "-q", "-b", "main")
        (self.repo / ".gitignore").write_text("target-*/\n")
        (self.repo / "f.txt").write_text("one\n")
        self.commit_all("first")

    def git(self, *args: str, cwd: Path | None = None) -> str:
        r = subprocess.run(["git", *args], cwd=cwd or self.repo, env=self.env, capture_output=True, text=True)
        self.assertEqual(r.returncode, 0, r.stderr)
        return r.stdout.strip()

    def commit_all(self, message: str) -> str:
        self.git("add", "-A")
        self.git("commit", "-q", "-m", message)
        return self.git("rev-parse", "HEAD")

    def sh(self, *args: str) -> subprocess.CompletedProcess:
        return _sh(*args, env=self.env)

    def refused(self, why: str, *args: str) -> None:
        r = self.sh(*args)
        self.assertNotEqual(r.returncode, 0, r.stdout)
        self.assertEqual(r.stdout, "")
        self.assertIn(why, r.stderr)

    def test_a_clean_checkout_gives_its_head(self):
        r = self.sh("from-checkout", str(self.repo))
        self.assertEqual((r.returncode, r.stdout), (0, self.git("rev-parse", "HEAD") + "\n"), r.stderr)

    def test_an_archive_copy_inside_a_checkout_is_refused(self):
        """The N-29 case: git would answer for the enclosing checkout, so the copy is refused."""
        copy = self.repo / "target-x" / "copy"
        copy.mkdir(parents=True)
        tar = subprocess.run(["git", "archive", "--format=tar", "HEAD"], cwd=self.repo, env=self.env,
                             capture_output=True, check=True).stdout
        subprocess.run(["tar", "-x", "-C", str(copy)], input=tar, check=True)
        self.assertTrue((copy / "f.txt").is_file())
        self.refused("not a checkout", "from-checkout", str(copy))
        # The copy sits in an ignored directory, so the checkout itself is still clean.
        self.assertEqual(self.sh("from-checkout", str(self.repo)).returncode, 0)

    def test_a_subdirectory_is_refused(self):
        (self.repo / "sub").mkdir()
        (self.repo / "sub" / "g.txt").write_text("g\n")
        self.commit_all("sub")
        self.refused("not a checkout", "from-checkout", str(self.repo / "sub"))

    def test_uncommitted_and_untracked_changes_are_refused(self):
        (self.repo / "u.txt").write_text("untracked\n")
        self.refused("uncommitted or untracked", "from-checkout", str(self.repo))
        self.commit_all("u")
        (self.repo / "f.txt").write_text("two\n")
        self.refused("uncommitted or untracked", "from-checkout", str(self.repo))

    def test_unchanged_refuses_a_moved_head_or_a_changed_tree(self):
        first = self.git("rev-parse", "HEAD")
        self.assertEqual(self.sh("unchanged", str(self.repo), first).returncode, 0)
        (self.repo / "h.txt").write_text("h\n")
        second = self.commit_all("second")
        self.refused("HEAD moved", "unchanged", str(self.repo), first)
        self.assertEqual(self.sh("unchanged", str(self.repo), second).returncode, 0)
        (self.repo / "f.txt").write_text("changed\n")
        self.refused("changed during the run", "unchanged", str(self.repo), second)
        self.refused("full commit id", "unchanged", str(self.repo), second[:7])

    def test_an_inherited_git_dir_does_not_redirect_it(self):
        other = self.tmp / "other"
        other.mkdir()
        self.git("init", "-q", "-b", "main", cwd=other)
        (other / "o.txt").write_text("o\n")
        self.git("add", "-A", cwd=other)
        self.git("commit", "-q", "-m", "other", cwd=other)
        env = dict(self.env, GIT_DIR=str(other / ".git"))
        r = _sh("from-checkout", str(self.repo), env=env)
        self.assertEqual((r.returncode, r.stdout), (0, self.git("rev-parse", "HEAD") + "\n"), r.stderr)


if __name__ == "__main__":
    unittest.main()
