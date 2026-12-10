"""Tests for tools/deploy_budget/budget.py: the exclusions against tools/deploy_web.sh, the budget
document (a synthetic one and the repository's), and the verdicts on a synthetic stage.

    python3 tools/deploy_budget/budget.py --check
"""
from __future__ import annotations

import re
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import budget  # noqa: E402

DOC = """# Deploy size budget

## Limits

| limit | Vercel Hobby | gate blocks above | source |
|---|---|---|---|
| `upload-bytes`: source files | 100 MB | 10 MB | docs |
| `upload-files`: files | 15,000 files | 5 files | docs |
| Function size | 250 MB | not measured here | docs |

## Areas

| area | paths in the upload | owner | budget |
|---|---|---|---|
| app | `assets/`, `index.html` | web | 2 MB |
| humans | `humans/` | BODY-B | 6 MB |
| day | `recordings/day.json` | DAY | 0.5 MB |
| recordings | `recordings/` | CAREHOME | 1 MB |
| unallocated | | maintainers | the rest |
"""


def stage(root: Path, files: dict[str, int]) -> Path:
    for rel, size in files.items():
        p = root / rel
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_bytes(b"x" * size)
    return root


class Exclusions(unittest.TestCase):
    def test_they_are_what_deploy_web_sh_keeps_out(self):
        script = (budget.ROOT / budget.DEPLOY_SCRIPT).read_text()
        rsync = [line for line in script.splitlines() if line.strip().startswith("rsync")]
        self.assertEqual(len(rsync), 1, "deploy_web.sh stages with one rsync line")
        excludes = set(re.findall(r"--exclude\s+(\S+)", rsync[0]))
        ignore = re.search(r"printf '%s\\n' (.*?) > \"\$STAGE/\.vercelignore\"", script)
        self.assertIsNotNone(ignore, "deploy_web.sh writes a .vercelignore")
        excludes |= set(re.findall(r"'([^']+)'", ignore.group(1)))
        self.assertEqual(excludes, set(budget.UPLOAD_EXCLUDES))

    def test_excluded_paths(self):
        self.assertTrue(budget.excluded(".vercel/project.json"))
        self.assertTrue(budget.excluded("renders/stream/full/cam.mp4"))
        self.assertTrue(budget.excluded(".env.local"))
        self.assertTrue(budget.excluded("assets/index-abc.js.map"))
        self.assertTrue(budget.excluded("target/debug/index"))
        self.assertFalse(budget.excluded("assets/index-abc.js"))
        self.assertFalse(budget.excluded("renders/stream/web/cam.mp4"))
        self.assertFalse(budget.excluded("environment.json"))


class Document(unittest.TestCase):
    def test_parse(self):
        b = budget.parse_budget(DOC)
        self.assertEqual(b.limits, {"upload-bytes": 10 * budget.MB, "upload-files": 5})
        self.assertEqual(b.hobby["upload-bytes"], "100 MB")
        self.assertEqual([a.name for a in b.areas], ["app", "humans", "day", "recordings"])
        self.assertEqual(b.areas[0].paths, ("assets/", "index.html"))
        self.assertEqual(b.areas[2].budget, 500_000)

    def test_a_missing_threshold_is_an_error(self):
        with self.assertRaisesRegex(budget.BudgetError, "upload-files"):
            budget.parse_budget(DOC.replace("| 5 files |", "| none |"))
        with self.assertRaisesRegex(budget.BudgetError, "Areas"):
            budget.parse_budget(DOC.split("## Areas")[0])

    def test_the_repository_budget_loads_and_fits_under_the_threshold(self):
        b = budget.parse_budget((budget.ROOT / budget.BUDGET_DOC).read_text())
        self.assertLessEqual(sum(a.budget for a in b.areas), b.limits["upload-bytes"])
        self.assertLess(b.limits["upload-bytes"], 100 * budget.MB)  # a margin under Vercel's 100 MB
        self.assertLess(b.limits["upload-files"], 15_000)
        names = [a.name for a in b.areas]
        for area in ("humans", "scene", "hardware", "mapping", "renders", "recordings"):
            self.assertIn(area, names)


class Verdicts(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)
        self.b = budget.parse_budget(DOC)

    def tearDown(self):
        self.tmp.cleanup()

    def test_within_budget(self):
        d = stage(self.root, {"assets/a.js": 1000, "humans/x.glb": 3000, ".vercel/project.json": 10**8})
        r = budget.judge(budget.upload_files([d]), self.b)
        self.assertEqual(r.problems, [])
        self.assertEqual((r.total, r.count), (4000, 2))
        self.assertEqual(r.largest[0], (3000, "humans/x.glb", "humans (BODY-B)"))

    def test_the_longest_path_decides_the_area(self):
        d = stage(self.root, {"recordings/day.json": 600_000, "recordings/wing.json": 100})
        r = budget.judge(budget.upload_files([d]), self.b)
        self.assertEqual(r.by_area["day"], 600_000)
        self.assertEqual(r.by_area["recordings"], 100)
        self.assertEqual(r.problems, ["area day (DAY) is 0.60 MB, above its 0.50 MB budget"])

    def test_every_file_needs_an_area_and_the_totals_block(self):
        d = stage(self.root, {f"humans/{i}.glb": 2 * budget.MB for i in range(5)} | {"stray.bin": 1})
        problems = budget.judge(budget.upload_files([d]), self.b).problems
        self.assertTrue(any("above the gate's 10.0 MB" in p for p in problems), problems)
        self.assertTrue(any("6 files, above the gate's 5" in p for p in problems), problems)
        self.assertTrue(any(p.startswith("stray.bin belongs to no area") for p in problems), problems)
        self.assertTrue(any(p.startswith("area humans (BODY-B)") for p in problems), problems)

    def test_two_stage_directories_are_one_upload(self):
        site = stage(self.root / "site", {"index.html": 10})
        fn = stage(self.root / "fn", {"assets/x.js": 20})
        self.assertEqual(budget.upload_files([site, fn]), {"index.html": 10, "assets/x.js": 20})

    def test_budgets_above_the_threshold_are_an_error(self):
        b = budget.parse_budget(DOC.replace("| 6 MB |", "| 9 MB |"))
        self.assertTrue(any("budgets add up to" in p for p in budget.judge({}, b).problems))

    def test_the_function_counts_only_when_the_deploy_stages_it(self):
        tree = stage(self.root / "tree", {})
        script = tree / budget.DEPLOY_SCRIPT
        script.parent.mkdir(parents=True)
        script.write_text("rsync -a dist/ stage/\n")
        self.assertFalse(budget.deploy_stages_function(tree))
        script.write_text("python3 tools/cloud/stage_function.py --src . --stage stage\n")
        self.assertTrue(budget.deploy_stages_function(tree))


if __name__ == "__main__":
    unittest.main()
