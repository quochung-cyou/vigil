#!/usr/bin/env python3
"""Deploy size budget: measure what tools/deploy_web.sh uploads to Vercel and check it against
Vercel's Hobby limits and the per-area budgets in docs/DEPLOY_BUDGET.md (the single source of
both: its "Limits" table cites Vercel's documentation, its "Areas" table gives each part of the
upload a path, an owner and a budget).

  tools/deploy_budget/budget.py --upload DIR [--upload DIR ...]
        measure these directories as one upload (tools/deploy_web.sh passes its stage)
  tools/deploy_budget/budget.py --tree TREE --site DIST --work DIR
        the deploy gate: TREE's site build DIST, plus the function's staged sources when
        TREE's tools/deploy_web.sh stages them (tools/cloud/stage_function.py into DIR)
  tools/deploy_budget/budget.py --check
        self-test

Options: --budget FILE (default docs/DEPLOY_BUDGET.md of the tree or repository), --top N
(the N largest files with their owners; default 20).

A directory is measured as the Vercel CLI uploads it: every file except the ones
tools/deploy_web.sh keeps out of the upload (UPLOAD_EXCLUDES, checked against the script by the
self-test). Sizes are in decimal megabytes (1 MB = 10^6 bytes, the stricter reading of
Vercel's "100 MB"). Exit status 1 when the upload is above the gate's threshold in bytes or in
files, when an area is above its budget, when a file belongs to no area, or when the area
budgets add up to more than the threshold.
"""
from __future__ import annotations

import argparse
import fnmatch
import re
import subprocess
import sys
import unittest
from dataclasses import dataclass
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
BUDGET_DOC = Path("docs/DEPLOY_BUDGET.md")
DEPLOY_SCRIPT = Path("tools/deploy_web.sh")
STAGE_FUNCTION = Path("tools/cloud/stage_function.py")

UPLOAD_EXCLUDES = (".vercel", "renders/stream/full", ".env*", ".gitignore", "target", "*.map")
"""What tools/deploy_web.sh keeps out of the upload: its rsync --excludes and its .vercelignore."""

MB = 1_000_000
UNITS = {"MB": MB, "kB": 1_000, "files": 1}


class BudgetError(Exception):
    """docs/DEPLOY_BUDGET.md is missing a table or a row does not parse."""


@dataclass(frozen=True)
class Area:
    name: str
    paths: tuple[str, ...]
    owner: str
    budget: int  # bytes


@dataclass(frozen=True)
class Budget:
    limits: dict[str, int]  # key -> the gate's threshold (bytes or files)
    hobby: dict[str, str]  # key -> Vercel's limit as the doc quotes it
    areas: tuple[Area, ...]


def section(text: str, title: str) -> list[list[str]]:
    """The rows (cells) of the first table under '## title'."""
    if f"## {title}" not in text:
        raise BudgetError(f"no '## {title}' section")
    body = text.split(f"## {title}", 1)[1].split("\n## ", 1)[0]
    rows = []
    for line in body.splitlines():
        if not line.strip().startswith("|"):
            continue
        cells = [c.strip() for c in line.strip().strip("|").split("|")]
        if set("".join(cells)) <= set("-: "):
            continue
        rows.append(cells)
    return rows[1:]  # without the header


def quantity(cell: str, what: str) -> int:
    m = re.search(r"([\d,]+(?:\.\d+)?)\s*(MB|kB|files)\b", cell)
    if not m:
        raise BudgetError(f"{what}: '{cell}' is not a size (e.g. '95 MB') or a count (e.g. '13,500 files')")
    return round(float(m.group(1).replace(",", "")) * UNITS[m.group(2)])


def parse_budget(text: str) -> Budget:
    limits, hobby = {}, {}
    for cells in section(text, "Limits"):
        key = re.search(r"`([a-z-]+)`", cells[0]) if cells else None
        if key and len(cells) >= 3 and re.search(r"\d", cells[2]):
            limits[key.group(1)] = quantity(cells[2], key.group(1))
            hobby[key.group(1)] = cells[1]
    for needed in ("upload-bytes", "upload-files"):
        if needed not in limits:
            raise BudgetError(f"the Limits table has no `{needed}` row with a threshold")
    areas = []
    for cells in section(text, "Areas"):
        if len(cells) < 4:
            raise BudgetError(f"Areas row {cells}: needs area | paths | owner | budget")
        paths = tuple(re.findall(r"`([^`]+)`", cells[1]))
        if not paths:
            continue  # a row with no paths (the unallocated remainder) is documentation
        areas.append(Area(cells[0], paths, cells[2], quantity(cells[3], f"area {cells[0]}")))
    if not areas:
        raise BudgetError("the Areas table has no rows")
    return Budget(limits, hobby, tuple(areas))


def excluded(rel: str) -> bool:
    segments = rel.split("/")
    for pattern in UPLOAD_EXCLUDES:
        if "/" in pattern:
            if rel == pattern or rel.startswith(pattern + "/"):
                return True
        elif any(fnmatch.fnmatch(s, pattern) for s in segments):
            return True
    return False


def upload_files(dirs: list[Path]) -> dict[str, int]:
    """Relative path -> size of every file the CLI would upload from these stage directories."""
    files: dict[str, int] = {}
    for d in dirs:
        for p in sorted(d.rglob("*")):
            if p.is_file():
                rel = p.relative_to(d).as_posix()
                if not excluded(rel):
                    files[rel] = p.stat().st_size
    return files


def area_of(rel: str, areas: tuple[Area, ...]) -> Area | None:
    best, best_len = None, -1
    for a in areas:
        for t in a.paths:
            hit = rel.startswith(t) if t.endswith("/") else fnmatch.fnmatch(rel, t)
            if hit and len(t) > best_len:
                best, best_len = a, len(t)
    return best


@dataclass
class Report:
    total: int
    count: int
    by_area: dict[str, int]
    unassigned: list[str]
    problems: list[str]
    largest: list[tuple[int, str, str]]  # size, path, "area (owner)"


def judge(files: dict[str, int], budget: Budget, top: int = 20) -> Report:
    by_area = {a.name: 0 for a in budget.areas}
    unassigned, largest = [], []
    for rel, size in files.items():
        a = area_of(rel, budget.areas)
        if a is None:
            unassigned.append(rel)
        else:
            by_area[a.name] += size
        largest.append((size, rel, f"{a.name} ({a.owner})" if a else "no area"))
    largest.sort(key=lambda x: (-x[0], x[1]))
    total, count = sum(files.values()), len(files)
    problems = []
    if total > budget.limits["upload-bytes"]:
        problems.append(f"the upload is {total / MB:.1f} MB, above the gate's {budget.limits['upload-bytes'] / MB:.1f} MB "
                        f"(Vercel Hobby: {budget.hobby['upload-bytes']})")
    if count > budget.limits["upload-files"]:
        problems.append(f"the upload has {count} files, above the gate's {budget.limits['upload-files']} "
                        f"(Vercel Hobby: {budget.hobby['upload-files']})")
    for a in budget.areas:
        if by_area[a.name] > a.budget:
            problems.append(f"area {a.name} ({a.owner}) is {by_area[a.name] / MB:.2f} MB, above its {a.budget / MB:.2f} MB budget")
    allocated = sum(a.budget for a in budget.areas)
    if allocated > budget.limits["upload-bytes"]:
        problems.append(f"the area budgets add up to {allocated / MB:.1f} MB, more than the gate's "
                        f"{budget.limits['upload-bytes'] / MB:.1f} MB")
    for rel in unassigned[:20]:
        problems.append(f"{rel} belongs to no area of docs/DEPLOY_BUDGET.md (add its path to an owner's row)")
    return Report(total, count, by_area, unassigned, problems, largest[:top])


def render(report: Report, budget: Budget) -> str:
    lim = budget.limits
    allocated = sum(a.budget for a in budget.areas)
    w = max(len("unallocated"), *(len(a.name) for a in budget.areas))
    ow = max(len("owner"), *(len(a.owner) for a in budget.areas))
    out = [f"deploy size: {report.total / MB:.1f} MB in {report.count} files "
           f"(gate blocks above {lim['upload-bytes'] / MB:.1f} MB or {lim['upload-files']} files; "
           f"Vercel Hobby: {budget.hobby['upload-bytes']}, {budget.hobby['upload-files']})",
           f"  {'area':{w}s}  {'owner':{ow}s}  {'now':>9s}  {'budget':>9s}"]
    for a in budget.areas:
        flag = "  OVER" if report.by_area[a.name] > a.budget else ""
        out.append(f"  {a.name:{w}s}  {a.owner:{ow}s}  {report.by_area[a.name] / MB:6.2f} MB  {a.budget / MB:6.2f} MB{flag}")
    out.append(f"  {'unallocated':{w}s}  {'':{ow}s}  {'':9s}  {(lim['upload-bytes'] - allocated) / MB:6.2f} MB")
    out.append(f"largest {len(report.largest)} files:")
    out += [f"  {size / MB:7.2f} MB  {rel}  [{who}]" for size, rel, who in report.largest]
    out += [f"OVER BUDGET: {p}" for p in report.problems]
    out.append("deploy size: OK" if not report.problems else f"deploy size: {len(report.problems)} problem(s)")
    return "\n".join(out)


def deploy_stages_function(tree: Path) -> bool:
    """Whether the tree's deploy uploads the function's sources (it calls stage_function.py)."""
    script = tree / DEPLOY_SCRIPT
    return script.is_file() and STAGE_FUNCTION.name in script.read_text()


def stage_function(tree: Path, work: Path) -> Path:
    stage = work / "function-stage"
    stage.mkdir(parents=True, exist_ok=True)
    p = subprocess.run([sys.executable, str(tree / STAGE_FUNCTION), "--src", str(tree), "--stage", str(stage)],
                       capture_output=True, text=True)
    if p.returncode != 0:
        raise BudgetError(f"{STAGE_FUNCTION} failed: {(p.stderr or p.stdout).strip()[-300:]}")
    return stage


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--upload", type=Path, action="append", default=[], help="a stage directory (repeatable)")
    ap.add_argument("--tree", type=Path, help="the repository tree whose deploy is measured (gate mode)")
    ap.add_argument("--site", type=Path, help="with --tree: the site build (vite build --outDir)")
    ap.add_argument("--work", type=Path, help="with --tree: scratch for the function's staged sources")
    ap.add_argument("--budget", type=Path, help="docs/DEPLOY_BUDGET.md (default: the tree's, else this repository's)")
    ap.add_argument("--top", type=int, default=20)
    ap.add_argument("--check", action="store_true", help="self-test")
    args = ap.parse_args(argv)
    if args.check:
        suite = unittest.defaultTestLoader.discover(str(HERE), pattern="test_*.py", top_level_dir=str(HERE))
        ok = unittest.TextTestRunner(verbosity=1).run(suite).wasSuccessful()
        print("check: OK" if ok else "check: FAILED")
        return 0 if ok else 1
    try:
        dirs = list(args.upload)
        if args.tree:
            if not (args.site and args.work):
                ap.error("--tree needs --site and --work")
            dirs.append(args.site)
            if deploy_stages_function(args.tree):
                dirs.append(stage_function(args.tree, args.work))
        if not dirs:
            ap.error("give --upload DIR or --tree TREE --site DIST --work DIR")
        for d in dirs:
            if not d.is_dir():
                raise BudgetError(f"no directory {d}")
        doc = args.budget or ((args.tree or ROOT) / BUDGET_DOC)
        budget = parse_budget(doc.read_text())
    except (BudgetError, OSError) as e:
        print(f"deploy size: ERROR: {e}", file=sys.stderr)
        return 1
    report = judge(upload_files(dirs), budget, args.top)
    print(render(report, budget))
    return 1 if report.problems else 0


if __name__ == "__main__":
    sys.exit(main())
