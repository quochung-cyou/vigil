"""tools/devices/sync_web.py's --root: the gate runs HEAD's copy of the tool on a patched tree this way
(tools/gate.sh devices-sync), so every source is read, and every copy checked or written, under that
tree, never under the tool's own. Also: a copy it does not publish is stale, and the run manifests it
publishes must be the runs the coverage and the field name.

    python3 -m unittest discover -s tools/devices -p 'test_*.py'
"""
import contextlib
import io
import json
import pathlib
import shutil
import sys
import tempfile
import unittest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import sync_web as s  # noqa: E402


def run(*args: str) -> tuple[int, str]:
    out = io.StringIO()
    with contextlib.redirect_stdout(out):
        try:
            s.main(list(args))
            code = 0
        except SystemExit as e:
            code = e.code or 0
    return code, out.getvalue()


def copy_sources(root: pathlib.Path) -> None:
    for src in s.SOURCES.values():
        (root / src).parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(s.ROOT / src, root / src)


def edit_json(path: pathlib.Path, edit) -> None:
    doc = json.loads(path.read_bytes())
    edit(doc)
    path.write_text(json.dumps(doc, indent=1) + "\n")


class Root(unittest.TestCase):
    def test_the_root_flag_reads_and_writes_that_tree_only(self):
        own = s.OUT / "manifest.json"
        own_before = own.read_bytes() if own.exists() else None
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            copy_sources(root)
            self.assertEqual(run("--check", "--root", tmp)[0], 1)  # no copies there yet
            self.assertEqual(run("--root", tmp)[0], 0)  # written there
            self.assertTrue((root / "web/public/devices/manifest.json").is_file())
            code, out = run("--check", "--root", tmp)
            self.assertEqual(code, 0, out)  # they match there
            src = root / s.SOURCES["bedroom_acoustics.json"]
            src.write_bytes(src.read_bytes() + b"\n")
            code, out = run("--check", "--root", tmp)
            self.assertEqual(code, 1, out)  # a source changed without its copy
            self.assertIn("DIFFERS web/public/devices/bedroom_acoustics.json", out)
        self.assertEqual(own.read_bytes() if own.exists() else None, own_before)  # own tree untouched


class Published(unittest.TestCase):
    def test_a_copy_it_does_not_publish_is_stale_and_a_write_removes_it(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            copy_sources(root)
            self.assertEqual(run("--root", tmp)[0], 0)
            # The vertical run of the maps before the door sets, which this tool once published.
            old = root / "web/public/devices/radio_channel_manifest.json"
            old.write_text("{}\n")
            code, out = run("--check", "--root", tmp)
            self.assertEqual(code, 1, out)
            self.assertIn("STALE   web/public/devices/radio_channel_manifest.json", out)
            code, out = run("--root", tmp)
            self.assertEqual(code, 0, out)
            self.assertIn("removed web/public/devices/radio_channel_manifest.json", out)
            self.assertFalse(old.exists())
            self.assertEqual(run("--check", "--root", tmp)[0], 0)

    def test_the_run_manifests_are_the_runs_the_coverage_and_the_field_name(self):
        runs = sorted(src for src in s.SOURCES.values() if src.startswith(s.RUNS))
        self.assertEqual(len(runs), 4)
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            copy_sources(root)
            self.assertEqual(run("--root", tmp)[0], 0)  # the tree's own sources agree
            # The coverage made from one run fewer: refused, nothing written.
            coverage = root / s.SOURCES["ecall_coverage.json"]
            edit_json(coverage, lambda d: d["inputs"]["fullSet"]["runs"].pop())
            code, out = run("--check", "--root", tmp)
            self.assertEqual(code, 1, out)
            self.assertIn("is published, but ecall_coverage.json does not name that run", out)
            manifest = root / "web/public/devices/manifest.json"
            before = manifest.read_bytes()
            code, out = run("--root", tmp)
            self.assertEqual(code, 1, out)
            self.assertIn("nothing written", out)
            self.assertEqual(manifest.read_bytes(), before)
            # A run manifest that is not the one the coverage records.
            shutil.copyfile(s.ROOT / s.SOURCES["ecall_coverage.json"], coverage)
            m = root / runs[0]
            m.write_bytes(m.read_bytes() + b"\n")
            code, out = run("--check", "--root", tmp)
            self.assertEqual(code, 1, out)
            self.assertIn(f"ecall_coverage.json names {runs[0]} with sha256", out)
            # The field of one door set only.
            shutil.copyfile(s.ROOT / runs[0], m)
            edit_json(root / s.SOURCES["ecall_field.json"], lambda d: d["inputs"]["doorSets"].pop())
            code, out = run("--check", "--root", tmp)
            self.assertEqual(code, 1, out)
            self.assertIn("ecall_field.json's door sets name other runs", out)


if __name__ == "__main__":
    unittest.main()
