"""The test-repository git environment (#205): git_env.own_repo (Python) and git_env.sh's
vigil_git_own_repo (shell), each run as its users run it, with GIT_DIR, GIT_WORK_TREE and
GIT_INDEX_FILE (and the other two it removes) planted in the environment, pointing into the test's
own temporary directory. The test's `git init` and commit land in its own repository and nothing
appears where the variables point. The control: the same variables send a plain `git init` to the
planted repository and write the planted work tree into its config, as on 2026-11-19.
check.py --check runs this file (test_*.py), so the gate does."""

from __future__ import annotations

import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import git_env  # noqa: E402

GIT_ENV_SH = HERE / "git_env.sh"
# A commit in the test's repository: a fixed author, no signing.
COMMIT = ("-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false",
          "commit", "-q", "--allow-empty", "-m", "planted")


def _unplanted() -> dict[str, str]:
    """The environment for the test's own checks of what happened: none of the variables."""
    return {k: v for k, v in os.environ.items() if k not in git_env.REDIRECTS}


class Planted(unittest.TestCase):
    def setUp(self):
        self.assertIsNotNone(shutil.which("git"), "git is needed to test the git environment")
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.d = Path(tmp.name).resolve()
        self.repo = self.d / "repo"
        self.planted = self.d / "planted"
        self.repo.mkdir()
        self.planted.mkdir()
        # Every variable the helpers remove, each at a path of its own under planted/.
        self.plant = {name: str(self.planted / name.lower()) for name in git_env.REDIRECTS}

    def landed_in_own_repo(self) -> None:
        log = subprocess.run(["git", "-C", str(self.repo), "log", "--format=%s"], env=_unplanted(),
                             capture_output=True, text=True)
        self.assertEqual((log.returncode, log.stdout), (0, "planted\n"), log.stderr)
        self.assertTrue((self.repo / ".git" / "HEAD").is_file(), "the test's repository is its own")
        self.assertEqual(sorted(self.planted.iterdir()), [], "nothing under the planted paths")

    def test_own_repo_keeps_the_planted_variables_from_the_tests_git(self):
        plant = mock.patch.dict(os.environ, self.plant)
        plant.start()
        self.addCleanup(plant.stop)  # before own_repo's cleanup, so undone after it
        git_env.own_repo(self)
        for args in (("init", "-q"), COMMIT):
            r = subprocess.run(["git", "-C", str(self.repo), *args], capture_output=True, text=True)
            self.assertEqual(r.returncode, 0, r.stderr)
        self.landed_in_own_repo()

    def test_own_repo_removes_exactly_its_variables_until_the_test_ends(self):
        with mock.patch.dict(os.environ, {**self.plant, "GIT_CEILING_DIRECTORIES": str(self.d)}):
            case = unittest.TestCase()
            git_env.own_repo(case)
            self.assertEqual([n for n in git_env.REDIRECTS if n in os.environ], [])
            self.assertEqual(os.environ["GIT_CEILING_DIRECTORIES"], str(self.d), "it redirects nothing: kept")
            case.doCleanups()
            self.assertEqual({n: os.environ.get(n) for n in git_env.REDIRECTS}, self.plant, "put back")

    def test_vigil_git_own_repo_keeps_the_planted_variables_from_a_self_tests_git(self):
        script = '. "$1" && vigil_git_own_repo && git -C "$2" init -q && git -C "$2" "${@:3}"'
        r = subprocess.run(["bash", "-c", script, "bash", str(GIT_ENV_SH), str(self.repo), *COMMIT],
                           env={**os.environ, **self.plant}, capture_output=True, text=True)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.landed_in_own_repo()

    def test_the_shell_helper_unsets_the_python_helpers_variables(self):
        listed = subprocess.run(["bash", "-c", '. "$1" && printf "%s\\n" "${VIGIL_GIT_REDIRECTS[@]}"', "bash",
                                 str(GIT_ENV_SH)], capture_output=True, text=True)
        self.assertEqual(tuple(listed.stdout.split()), git_env.REDIRECTS, listed.stderr)
        left = subprocess.run(["bash", "-c", '. "$1" && vigil_git_own_repo && env -0', "bash", str(GIT_ENV_SH)],
                              env={**os.environ, **self.plant, "GIT_CEILING_DIRECTORIES": str(self.d)},
                              capture_output=True, text=True)
        names = {e.split("=", 1)[0] for e in left.stdout.split("\0") if e}
        self.assertEqual(names & set(git_env.REDIRECTS), set(), left.stderr)
        self.assertIn("GIT_CEILING_DIRECTORIES", names, "it redirects nothing: kept")

    def test_without_a_helper_the_planted_variables_redirect_git(self):
        """The control: GIT_DIR, GIT_WORK_TREE and GIT_INDEX_FILE planted, a plain `git init` in the
        test's repository makes the planted one instead and records the planted work tree in it."""
        work_tree = self.planted / "work-tree"
        work_tree.mkdir()  # git init needs the work tree it is given to exist
        plant = {"GIT_DIR": str(self.planted / "git-dir"), "GIT_WORK_TREE": str(work_tree),
                 "GIT_INDEX_FILE": str(self.planted / "index")}
        r = subprocess.run(["git", "-C", str(self.repo), "init", "-q"], env={**_unplanted(), **plant},
                           capture_output=True, text=True)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertTrue((self.planted / "git-dir" / "HEAD").is_file(), "the planted repository was made")
        self.assertFalse((self.repo / ".git").exists(), "the test's repository was not")
        got = subprocess.run(["git", "config", "--file", str(self.planted / "git-dir" / "config"), "core.worktree"],
                             env=_unplanted(), capture_output=True, text=True)
        self.assertEqual(Path(got.stdout.strip()).resolve(), work_tree, got.stderr)

    def test_the_commit_and_sync_self_tests_keep_the_planted_variables_out(self):
        """tools/commit_patch.sh --check and tools/sync_tree.sh --check, the real scripts, with the
        variables planted (at paths of each run's own) and their repository root (COMMIT_PATCH_REPO,
        SYNC_TREE_REPO: where their scratch repositories go) in this test's directory: each passes,
        makes its scratch repository there, and nothing is at the planted paths."""
        for script, root_var, scratch in (("commit_patch.sh", "COMMIT_PATCH_REPO", "commit-selftest"),
                                          ("sync_tree.sh", "SYNC_TREE_REPO", "sync-selftest")):
            with self.subTest(script):
                root, planted = self.d / script, self.d / f"planted-{script}"
                planted.mkdir()
                plant = {name: str(planted / name.lower()) for name in git_env.REDIRECTS}
                r = subprocess.run(["bash", str(HERE.parent / script), "--check"], capture_output=True, text=True,
                                   env={**os.environ, **plant, root_var: str(root)})
                self.assertEqual((r.returncode, r.stdout.splitlines()[-1:]), (0, ["check: OK"]), r.stderr)
                self.assertTrue((root / "code/target-verify" / scratch / "repo/.git/HEAD").is_file())
                self.assertEqual(sorted(planted.iterdir()), [], "nothing under the planted paths")


if __name__ == "__main__":
    unittest.main()
