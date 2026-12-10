"""tools/humans/sync_web.py's --root: the gate runs HEAD's copy of the tool on a patched tree this way
(tools/gate.sh humans-sync), so the sources, the copies, the provenance and the git history it reads
are that tree's, never the tool's own.

    python3 -m unittest discover -s tools/humans -p 'test_sync_web.py'
"""
from __future__ import annotations

import contextlib
import io
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import sync_web as s  # noqa: E402

sys.path.append(str(Path(__file__).resolve().parents[1] / "provenance"))  # git_env: a test repository's git (#205)
import git_env  # noqa: E402


def git(root: Path, *args: str) -> None:
    subprocess.run(["git", "-C", str(root), "-c", "user.name=test", "-c", "user.email=test@localhost", *args],
                   check=True, capture_output=True)


def run(*args: str) -> tuple[int, str]:
    out = io.StringIO()
    with contextlib.redirect_stdout(out):
        code = s.main(list(args))
    return code, out.getvalue()


class Root(unittest.TestCase):
    def setUp(self):
        own = Path(s.__file__).resolve().parents[2]
        self.addCleanup(s.use_root, own)  # main(--root) re-roots the module; every other test reads the tool's own tree

    def test_the_root_flag_reads_and_writes_that_tree_only(self):
        git_env.own_repo(self)  # neither git() nor sync_web.py's git on the repository inherits a GIT_DIR (#205)
        own = s.PROVENANCE
        own_before = own.read_bytes() if own.exists() else None
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            src = root / "assets/humans"
            src.mkdir(parents=True)
            (src / "manifest.json").write_text(json.dumps(
                {"requiredLods": ["lod0"], "characters": {"a": {"files": {"lod0": {"file": "a_lod0.glb"}}}}}))
            (src / "a_lod0.glb").write_bytes(b"glb")
            (src / s.LIFT).write_text("{}")
            git(root, "init", "-q")
            git(root, "add", "-A")
            git(root, "commit", "-q", "-m", "sources")
            self.assertEqual(run("--check", "--root", tmp)[0], 1)  # no copies there yet
            self.assertEqual(run("--root", tmp)[0], 0)  # copied there, with the provenance at that tree's HEAD
            self.assertTrue((root / "web/public/humans/a_lod0.glb").is_file())
            code, out = run("--check", "--root", tmp)
            self.assertEqual(code, 0, out)  # they match there
            (src / "a_lod0.glb").write_bytes(b"glb2")
            code, out = run("--check", "--root", tmp)
            self.assertEqual(code, 1, out)  # a source changed without its copy
            self.assertIn("DIFFERS web/public/humans/a_lod0.glb", out)
        self.assertEqual(own.read_bytes() if own.exists() else None, own_before)  # own tree untouched


if __name__ == "__main__":
    unittest.main()
