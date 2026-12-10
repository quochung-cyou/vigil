#!/usr/bin/env python3
"""The website's generated contract files against a fresh export, or a self-test.

web/src/data/contract/generated holds what the crates' tests write into
TS_RS_EXPORT_DIR (code/.cargo/config.toml points it there):
  - ts-rs's TypeScript of every contract type (vigil-contract, and vigil-core's
    shared enums with its `ts` feature), written by the export_bindings tests;
  - JSON the web and the tools read, written by five tests (EXPORTERS below).

--check runs exactly those tests with TS_RS_EXPORT_DIR set to a temporary
directory, never the tree it checks, and compares the two directories:
  DIFFERS <path>   the tree's file differs from the fresh export
  MISSING <path>   the export writes it, the tree lacks it
  STALE <path>     the tree has it, no export writes it any more
(paths repository-relative, the form the gate's wrap reads as findings).

    python3 tools/contract/ts_sync.py --check [--root DIR] [--cargo PATH] [--release]
    python3 tools/contract/ts_sync.py --self-test

--release builds the tests in release (verify_patch's build dir is release);
the gate's is debug. CARGO_TARGET_DIR and CARGO_BUILD_JOBS come from the caller.
"""

from __future__ import annotations

import argparse
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
GENERATED = Path("web/src/data/contract/generated")

EXPORTERS: list[str] = [
    "export_bindings_",  # ts-rs: every contract type (vigil-contract) and vigil-core's shared enums
    "write_the_cases_for_the_other_readers",  # vigil-contract calendar.rs: wallClockCases.json
    "write_the_commissioning_cases_for_the_other_readers",  # vigil-contract site_files.rs: commissioningRefusalCases.json (tools/fixtures)
    "write_the_timing_note_for_the_web",  # vigil-world staff.rs: staffTimingNote.json
    "write_the_scores_note_for_the_web",  # vigil-perception-lab scores_note.rs: perceptionScoresNote.json
    "write_the_door_leaf_for_the_web",  # vigil-scene door_web.rs: doorLeafCases.json, doorLeafMaterial.json
]
"""Every test that writes into TS_RS_EXPORT_DIR, by name (substring filters). They run as one
`cargo test --workspace --lib` so the workspace's features apply (vigil-core with `ts`, as
vigil-contract asks) and the build is the one cargo test --workspace makes: verify_patch's
cargo-test step has built every binary already. A new writer must be listed here: its file
would otherwise read as STALE."""


def files(d: Path) -> dict[str, bytes]:
    """Every file under `d`, by its path relative to `d`."""
    return {p.relative_to(d).as_posix(): p.read_bytes() for p in sorted(d.rglob("*")) if p.is_file()}


def compare(fresh: Path, tree: Path, label: Path) -> list[str]:
    """The DIFFERS / MISSING / STALE lines for `tree` against `fresh` (paths under `label`)."""
    a, b = files(fresh), files(tree)
    out = []
    for name in sorted(set(a) | set(b)):
        path = (label / name).as_posix()
        if name not in b:
            out.append(f"MISSING {path}")
        elif name not in a:
            out.append(f"STALE {path}")
        elif a[name] != b[name]:
            out.append(f"DIFFERS {path}")
    return out


def export(root: Path, into: Path, cargo: str, release: bool) -> None:
    """Run every exporter with TS_RS_EXPORT_DIR = `into` (an environment value wins over .cargo/config's)."""
    env = {**os.environ, "TS_RS_EXPORT_DIR": str(into)}
    cmd = [cargo, "test", "-q", "--workspace", "--lib", *(["--release"] if release else []), "--", *EXPORTERS]
    p = subprocess.run(cmd, cwd=root / "code", env=env, capture_output=True, text=True)
    if p.returncode != 0:
        tail = "\n".join((p.stdout + p.stderr).strip().splitlines()[-20:])
        raise SystemExit(f"ts_sync: {' '.join(cmd)} failed:\n{tail}")


def check(root: Path, cargo: str, release: bool) -> int:
    tree = root / GENERATED
    with tempfile.TemporaryDirectory(prefix="vigil-ts-sync-") as tmp:
        fresh = Path(tmp)
        export(root, fresh, cargo, release)
        problems = compare(fresh, tree, GENERATED)
        n = len(files(fresh))
    for line in problems:
        print(line)
    if problems:
        print(f"check: {len(problems)} problem(s) in {GENERATED} against a fresh export ({n} files)")
        return 1
    print(f"check: OK ({n} files in {GENERATED} identical to a fresh export)")
    return 0


def self_test() -> int:
    with tempfile.TemporaryDirectory(prefix="vigil-ts-sync-test-") as tmp:
        fresh, tree = Path(tmp, "fresh"), Path(tmp, "tree")
        for d in (fresh, tree):
            d.mkdir()
        (fresh / "Same.ts").write_text("a")
        (tree / "Same.ts").write_text("a")
        (fresh / "Changed.ts").write_text("new doc")
        (tree / "Changed.ts").write_text("old doc")
        (fresh / "New.ts").write_text("n")
        (tree / "Gone.ts").write_text("g")
        got = compare(fresh, tree, GENERATED)
        want = [
            f"DIFFERS {GENERATED.as_posix()}/Changed.ts",
            f"STALE {GENERATED.as_posix()}/Gone.ts",
            f"MISSING {GENERATED.as_posix()}/New.ts",
        ]
        if got != want:
            print(f"self-test: compare gave {got}, expected {want}")
            return 1
        if compare(fresh, fresh, GENERATED):
            print("self-test: a directory differs from itself")
            return 1
    print("self-test: OK")
    return 0


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--check", action="store_true")
    ap.add_argument("--self-test", action="store_true")
    ap.add_argument("--root", type=Path, default=ROOT)
    ap.add_argument("--cargo", default=shutil.which("cargo") or str(Path.home() / ".cargo/bin/cargo"))
    ap.add_argument("--release", action="store_true")
    args = ap.parse_args()
    if args.self_test:
        return self_test()
    if args.check:
        return check(args.root.resolve(), args.cargo, args.release)
    ap.print_help()
    return 2


if __name__ == "__main__":
    sys.exit(main())
