"""Self-test of RV.5's write rule (safe_out.py) and of every tool that writes frames or images.

    REALGAP_WORK=<scratch dir below code/target-*/> python -I -B -m unittest discover -s tools/perception/realgap

The git tests build their own small repositories under REALGAP_WORK (`git init`), never touching another.
"""

import os
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest import mock

import safe_out

TREE = safe_out.TREE
IGNORED = {"perception/real/", "code/target-*/"}


def git(root: Path, *args: str) -> None:
    subprocess.run([safe_out.GIT, "-C", str(root), *args], env=safe_out.git_env(), check=True, capture_output=True)


class Verdict(unittest.TestCase):
    def test_only_below_the_two_ignored_places(self):
        for rel in (("perception", "real", "caucafall", "dev"), ("perception", "real", "urfall", "prepared", "frames.u8"), ("code", "target-realvideo", "out", "sheet.png"), ("code", "target-rvland", "x")):
            self.assertIsNone(safe_out.verdict(rel, IGNORED), rel)
        for rel in (
            ("docs", "results", "x.png"),
            ("web", "public", "x.png"),
            ("perception", "runs", "x.npz"),
            ("perception", "real"),  # the folder itself, not a path inside it
            ("code", "target-realvideo"),
            ("code", "crates", "x.png"),
            ("code", "targetx", "y.png"),
            ("tools", "perception", "realgap", "x.png"),
            (),
        ):
            self.assertIsNotNone(safe_out.verdict(rel, IGNORED), rel)
        self.assertIn("not inside a git repository", safe_out.verdict(None, IGNORED))

    def test_a_dropped_ignore_line_refuses(self):
        self.assertIn("perception/real/", safe_out.verdict(("perception", "real", "u", "f.u8"), {"code/target-*/"}))
        self.assertIn("code/target-*/", safe_out.verdict(("code", "target-a", "x"), {"perception/real/"}))

    def test_the_trees_gitignore_has_both_lines(self):
        self.assertTrue(IGNORED <= safe_out.ignore_lines(TREE), "the repository's .gitignore lost a line RV.5 relies on")

    def test_git_runs_without_any_of_the_callers_git_variables(self):
        planted = {"GIT_DIR": "/nonexistent", "GIT_WORK_TREE": "/nonexistent", "GIT_INDEX_FILE": "/nonexistent", "GIT_CONFIG_PARAMETERS": "'core.excludesfile=/x'", "GIT_CEILING_DIRECTORIES": "/"}
        with mock.patch.dict(os.environ, planted):
            env = safe_out.git_env()
        self.assertFalse([k for k in env if k.startswith("GIT_")])
        self.assertTrue(set(safe_out.GIT_ENV_DROP) <= set(planted))


class Check(unittest.TestCase):
    def setUp(self):
        work = os.environ.get("REALGAP_WORK")
        if not work:
            self.skipTest("REALGAP_WORK not set")
        self.tmp = tempfile.TemporaryDirectory(dir=work)
        self.d = Path(self.tmp.name)
        self.other = self.d / "tree"  # a tool tree elsewhere, so only the repository's rule applies
        self.other.mkdir()

    def tearDown(self):
        self.tmp.cleanup()

    def refused(self, p, tree=None):
        with self.assertRaises(SystemExit) as e:
            safe_out.check(p, tree=tree or self.other)
        self.assertTrue(str(e.exception).startswith("refused:"), str(e.exception))
        return str(e.exception)

    def repo(self, gitignore: str, with_git: bool) -> Path:
        g = self.d / ("git" if with_git else "text")
        g.mkdir()
        if with_git:
            git(g, "init", "-q")
        else:
            (g / ".git").mkdir()
        (g / ".gitignore").write_text(gitignore)
        (g / "docs").mkdir()
        (g / "code" / "target-a").mkdir(parents=True)
        return g

    def test_git_decides_what_is_ignored(self):
        if safe_out.GIT is None:
            self.skipTest("git is absent")
        g = self.repo("# comment\nperception/real/\ncode/target-*/\n!code/target-keep/\n", with_git=True)
        self.assertEqual(safe_out.check(g / "perception" / "real" / "x" / "frames.u8", tree=self.other), (g / "perception" / "real" / "x" / "frames.u8").resolve())
        self.assertTrue(safe_out.check(g / "code" / "target-a" / "out" / "s.png", tree=self.other))
        for bad in (g / "docs" / "s.png", g / "web" / "public" / "s.png", g / "s.png", g / "code" / "target-a"):
            self.refused(bad)
        # A later "!" line: the text rule would allow it, git does not.
        self.assertIsNone(safe_out.verdict(("code", "target-keep", "s.png"), safe_out.ignore_lines(g)))
        self.assertIn("not ignored by the root .gitignore", self.refused(g / "code" / "target-keep" / "s.png"))
        # A tracked file inside an ignored folder is not ignored: refused.
        (g / "code" / "target-a" / "tracked.png").write_bytes(b"x")
        git(g, "add", "-f", "code/target-a/tracked.png")
        self.assertIn("not ignored by the root .gitignore", self.refused(g / "code" / "target-a" / "tracked.png"))
        # Ignored only by .git/info/exclude, or by a nested .gitignore: not the root .gitignore's, refused.
        (g / "code" / "target-x").mkdir()
        (g / ".gitignore").write_text("perception/real/\ncode/target-a/\n")
        (g / ".git" / "info").mkdir(exist_ok=True)
        (g / ".git" / "info" / "exclude").write_text("code/target-x/\n")
        self.assertIn("not ignored by the root .gitignore", self.refused(g / "code" / "target-x" / "s.png"))
        (g / "code" / ".gitignore").write_text("target-n/\n")
        self.assertIn("not ignored by the root .gitignore", self.refused(g / "code" / "target-n" / "s.png"))
        self.assertTrue(safe_out.check(g / "code" / "target-a" / "out" / "s.png", tree=self.other))
        (g / ".gitignore").write_text("# comment\nperception/real/\ncode/target-*/\n!code/target-keep/\n")
        # A symlink inside an ignored folder that leads to a tracked one is followed, then refused.
        (g / "code" / "target-a" / "esc").symlink_to(g / "docs")
        self.refused(g / "code" / "target-a" / "esc" / "s.png")
        # The caller's GIT_DIR does not reach git.
        with mock.patch.dict(os.environ, {"GIT_DIR": str(self.d / "nowhere")}):
            self.assertTrue(safe_out.check(g / "code" / "target-a" / "out2" / "s.png", tree=self.other))

    def test_a_broken_repository_refuses(self):
        if safe_out.GIT is None:
            self.skipTest("git is absent")
        g = self.repo("perception/real/\ncode/target-*/\n", with_git=False)  # .git is an empty folder: git fails
        self.assertIn("git check-ignore failed", self.refused(g / "code" / "target-a" / "s.png"))

    def test_without_git_the_text_rule_stands_in(self):
        g = self.repo("perception/real/\ncode/target-*/\n", with_git=False)
        with mock.patch.object(safe_out, "GIT", None):
            self.assertTrue(safe_out.check(g / "code" / "target-a" / "out" / "s.png", tree=self.other))
            self.refused(g / "docs" / "s.png")
            (g / ".gitignore").write_text("code/target-*/\n")
            self.refused(g / "perception" / "real" / "x" / "frames.u8")

    def test_the_tools_own_tree_keeps_its_docs_out_of_reach(self):
        g = self.repo("perception/real/\ncode/target-*/\n", with_git=safe_out.GIT is not None)
        t = g / "code" / "target-a" / "tree"
        (t / "docs").mkdir(parents=True)
        (t / ".gitignore").write_text("perception/real/\ncode/target-*/\n")
        self.assertIn("own tree", self.refused(t / "docs" / "s.png", tree=t))
        self.assertTrue(safe_out.check(t / "code" / "target-b" / "s.png", tree=t))
        self.assertTrue(safe_out.check(g / "code" / "target-a" / "out" / "s.png", tree=t))


class EveryImageTool(unittest.TestCase):
    """Each tool that writes frames or images refuses a tracked path before it reads anything (its inputs here do not exist)."""

    def refuses(self, main, argv, out: Path):
        with self.assertRaises(SystemExit) as e:
            main(argv)
        self.assertTrue(str(e.exception).startswith("refused:"), f"{main.__module__}: {e.exception}")
        self.assertFalse(out.exists())

    def test_tracked_paths_are_refused(self):
        import battery
        import caucafall_files
        import fg
        import infer
        import probes
        import sheet
        import split

        missing = str(TREE / "code" / "target-realvideo" / "no-such-input")
        cases = [
            (sheet.main, ["--set", missing, "--out"], TREE / "docs" / "results" / "rvguard.png"),
            (sheet.main, ["--set", missing, "--out"], TREE / "web" / "public" / "rvguard.png"),
            (probes.main, ["photo", "--src", missing, "--transforms", "blur:1.0", "--out"], TREE / "web" / "public" / "rvguard"),
            (probes.main, ["reproject", "--real", missing, "--fg", missing, "--base", missing, "--out"], TREE / "docs" / "rvguard"),
            (fg.main, ["--set", missing, "--out"], TREE / "perception" / "runs" / "rvguard.npz"),
            (infer.main, ["--model", missing, "--set", missing, "--out"], TREE / "docs" / "rvguard.npz"),
            (battery.main, ["--model", missing, "--dev", missing, "--dev-fg", missing, "--sim", missing, "--out"], TREE / "web" / "public" / "rvguard"),
            (caucafall_files.main, ["pin", missing, "--split", missing, "--out", str(TREE / "code" / "target-realvideo" / "no-pins.json"), "--test-rows"], TREE / "docs" / "rvguard-rows.json"),
        ]
        for main, argv, out in cases:
            self.refuses(main, argv + [str(out)], out)
        out = TREE / "docs" / "rvguard"
        self.refuses(split.main, ["subset", missing, "dev", missing, str(out)], out)


if __name__ == "__main__":
    unittest.main()
