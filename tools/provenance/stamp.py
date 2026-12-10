#!/usr/bin/env python3
"""The commit a generated file is stamped with, its inputs by content and the command that made
it (ledger N-29), for Python generators.

A stamp never asks git. Run from a copy of the tree (a git-archive scratch under the ignored
code/target-*/), git finds the enclosing repository, so its HEAD and its dirty state were recorded
for code that is not theirs, and a HEAD that moved during a run mixed commits in one output. The
commit comes from the run instead, --commit SHA or $VIGIL_COMMIT, exported once by the entry point
(tools/provenance/stamp.sh from-checkout, the one place that asks git, and only of a clean checkout
of its own), so every step of a run records the same one.

One rule set for Rust (code/crates/vigil-provenance), Python (this file) and shell (stamp.sh),
written once in stamp_vectors.json, which each language's tests run (test_stamp.py here):
  - a commit is a full id, 40 lower-case hex digits; "+wip", "-dirty", short, upper-case, empty
    and differing (--commit against $VIGIL_COMMIT) values are refused;
  - a run that publishes nothing says so (--draft) and records "draft": true and no commit; a run
    with neither is refused, so no run becomes a draft by forgetting;
  - inputs are recorded by content, {tree-relative path: sha256}, from the tree this file is in; a
    symlink or a path outside that tree is refused (data from outside is pinned by an in-tree sums
    file, as tools/radio/SHA256SUMS pins the FDTD channel set);
  - the command keeps the program's file name, tree-relative paths, and only the last component
    of a path outside the tree, so no machine's directories reach published data.
Whether the inputs are committed with those bytes at the stamped commit is the gate's check on a
real checkout (data_checks.py), not this file's. A generator lists its own source and this file
among its inputs, so that check covers its code too.

Use (the tools run with python -I, which leaves their own directory off sys.path):

    sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "provenance"))
    import stamp
    stamp.add_arguments(ap)
    args = ap.parse_args()
    record = {**stamp.from_args(args, ap),
              "command": stamp.recorded_command(sys.argv),
              "inputs": stamp.inputs([Path(__file__), Path(stamp.__file__), *input_paths])}

  python3 -I tools/provenance/stamp.py --check      self-test (test_stamp.py, also run by check.py --check)
"""

from __future__ import annotations

import argparse
import hashlib
import os
import re
import stat
import sys
from collections.abc import Iterable, Mapping, Sequence
from pathlib import Path, PurePosixPath

ENV = "VIGIL_COMMIT"
TREE_ROOT = Path(__file__).resolve().parents[2]
"""The tree this file is in (tools/provenance/ sits two levels under it), never asked of git."""
COMMIT_ID = re.compile(r"[0-9a-f]{40}")
NO_COMMIT = (
    f"no commit: give --commit SHA or set {ENV} to the full commit id this run's code is at "
    "(tools/provenance/stamp.sh from-checkout), or --draft for a run that publishes nothing"
)


class StampError(ValueError):
    """A stamp, input or argument the rules refuse; the message says which and why."""


def is_commit_id(value: str) -> bool:
    """A full commit id: 40 lower-case hex digits."""
    return COMMIT_ID.fullmatch(value) is not None


def _checked(value: str, source: str) -> str:
    if value == "":
        raise StampError(f"{source} is set but empty (a failed $(...)?)")
    if not is_commit_id(value):
        raise StampError(
            f'{source}={value!r} is not a full commit id (40 lower-case hex digits; "+wip", "-dirty" and short ids are refused)'
        )
    return value


def stamp(commit: str | None, draft: bool, *, env: Mapping[str, str] | None = None) -> dict:
    """This run's stamp as a record's fields, {"commit": sha} or {"draft": True}, from its --commit
    argument (None: not given), its --draft flag and $VIGIL_COMMIT (from `env`, default the process
    environment; not read for a draft)."""
    if draft:
        if commit is not None:
            raise StampError("--draft records no commit: give --commit for a stamped run, or --draft, not both")
        return {"draft": True}
    env = os.environ if env is None else env
    arg = None if commit is None else _checked(commit, "--commit")
    from_env = env.get(ENV)
    from_env = None if from_env is None else _checked(from_env, ENV)
    if arg is not None and from_env is not None and arg != from_env:
        raise StampError(f"--commit {arg} and {ENV}={from_env} differ: one run, one commit")
    chosen = arg if arg is not None else from_env
    if chosen is None:
        raise StampError(NO_COMMIT)
    return {"commit": chosen}


def add_arguments(ap: argparse.ArgumentParser) -> None:
    """--commit SHA and --draft, as every generator takes them."""
    ap.add_argument(
        "--commit",
        metavar="SHA",
        help=f"the full commit id this run's code is at (default ${ENV}, which tools/provenance/stamp.sh "
        "from-checkout sets); required unless --draft",
    )
    ap.add_argument(
        "--draft",
        action="store_true",
        help='a development run: records "draft": true and no commit, so the gate refuses it anywhere published',
    )


def from_args(ns: argparse.Namespace, ap: argparse.ArgumentParser | None = None, *,
              env: Mapping[str, str] | None = None) -> dict:
    """The stamp from parsed --commit/--draft; a refusal is `ap.error` when a parser is given."""
    try:
        return stamp(ns.commit, ns.draft, env=env)
    except StampError as e:
        if ap is None:
            raise
        ap.error(str(e))
        raise  # ap.error exits; this keeps type checkers honest


def sha256_file(path: Path) -> str:
    """sha256 of a file's bytes, lower-case hex."""
    h = hashlib.sha256()
    with open(path, "rb") as f:
        while chunk := f.read(1 << 16):
            h.update(chunk)
    return h.hexdigest()


def _posix(rel: PurePosixPath | Path) -> str:
    return PurePosixPath(*rel.parts).as_posix() if rel.parts else "."


def inputs(paths: Iterable[os.PathLike | str], *, root: Path = TREE_ROOT) -> dict[str, str]:
    """`paths` by content in the tree `root` (default: this file's tree): each file by its
    tree-relative path and sha256, a directory by every regular file under it. A symlink, a path
    outside `root` or a path that does not exist is refused."""
    root = Path(root).resolve(strict=True)
    out: dict[str, str] = {}
    for p in paths:
        _add_input(root, Path(p), out)
    return dict(sorted(out.items()))


def _add_input(root: Path, p: Path, out: dict[str, str]) -> None:
    try:
        st = os.lstat(p)
    except FileNotFoundError:
        raise StampError(f"input {p}: does not exist") from None
    except OSError as e:
        raise StampError(f"input {p}: {e}") from None
    if stat.S_ISLNK(st.st_mode):
        raise StampError(f"input {p}: is a symlink; give the file it names")
    real = p.resolve(strict=True)
    try:
        rel = real.relative_to(root)
    except ValueError:
        raise StampError(
            f"input {p}: is outside the tree {root} (pin data from outside the tree by an in-tree sums file, "
            "as tools/radio/SHA256SUMS does)"
        ) from None
    if stat.S_ISDIR(st.st_mode):
        for child in sorted(real.iterdir()):
            _add_input(root, child, out)
    elif stat.S_ISREG(st.st_mode):
        out[_posix(rel)] = sha256_file(real)
    else:
        raise StampError(f"input {p}: is not a regular file or directory")


def recorded_command(argv: Sequence[str], *, root: Path = TREE_ROOT, cwd: Path | None = None) -> str:
    """`argv` as a record keeps it: the program by its file name; each word that names a path (it
    has a "/", or exists from `cwd`), also as a flag's =value, by its path in `root` when it
    resolves there, and by its last component when it lies outside; every other word as given, so
    the recorded command reads as it ran."""
    root = Path(root).resolve()
    cwd = Path.cwd() if cwd is None else Path(cwd)
    return " ".join(_last_component(a) if i == 0 else _recorded_arg(root, cwd, a) for i, a in enumerate(argv))


def recorded_path(word: str, *, root: Path = TREE_ROOT, cwd: Path | None = None) -> str:
    """One path word as a record keeps it (vigil-provenance's recorded_path): the rule of every word
    of `recorded_command` after the program's that is not a flag, with the same `root` and `cwd`
    (default: the working directory). tools/provenance/rerecord.py rewrites recorded paths by it."""
    return _recorded_word(Path(root).resolve(), Path.cwd() if cwd is None else Path(cwd), word)


def _last_component(a: str) -> str:
    name = PurePosixPath(a).name
    return a if name in ("", "..") else name


def _recorded_arg(root: Path, cwd: Path, a: str) -> str:
    if a.startswith("-"):
        flag, sep, value = a.partition("=")
        return f"{flag}={_recorded_word(root, cwd, value)}" if sep else a
    return _recorded_word(root, cwd, a)


def _resolve(p: Path, deep: bool) -> Path | None:
    """`p` resolved; a path that does not exist yet (an output) through its parent, and with `deep`
    one several directories down through its nearest existing ancestor, the missing components
    appended as given. None when a missing component is not a plain name (a ".." under a directory
    that does not exist), or without `deep` when the parent does not exist either."""
    missing: list[str] = []
    while True:
        try:
            return p.resolve(strict=True).joinpath(*reversed(missing))
        except (OSError, RuntimeError):
            pass
        if (missing and not deep) or p.name in ("", ".."):
            return None
        missing.append(p.name)
        p = p.parent


def _recorded_word(root: Path, cwd: Path, a: str) -> str:
    if not a:
        return a
    given = Path(a)
    absolute = given if given.is_absolute() else cwd / given
    if "/" not in a and not os.path.exists(absolute):
        return a
    # A word holding "//" (a URL's) is not taken for directories not made yet.
    resolved = _resolve(absolute, "//" not in a)
    if resolved is not None:
        try:
            return _posix(resolved.relative_to(root))
        except ValueError:
            return _last_component(a)
    if given.is_absolute():
        try:
            rel = PurePosixPath(a).relative_to(root)
        except ValueError:
            return _last_component(a)
        return _last_component(a) if ".." in rel.parts else _posix(rel)
    return a


def self_test() -> int:
    """Run test_stamp.py (the vectors through this file and stamp.sh, and the checkout checks)."""
    import unittest

    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import test_stamp

    suite = unittest.defaultTestLoader.loadTestsFromModule(test_stamp)
    return 0 if unittest.TextTestRunner(verbosity=1).run(suite).wasSuccessful() else 1


def main(argv: list[str] | None = None) -> int:
    argv = sys.argv[1:] if argv is None else argv
    if argv == ["--check"]:
        return self_test()
    print(__doc__, file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main())
