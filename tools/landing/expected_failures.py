#!/usr/bin/env python3
"""A landing commit's expected failures: one tools/verify_patch.sh run's failing tests, diffed
against the commit's expected-failures file (docs/landing/expected_failures.txt).

  python3 -I tools/landing/expected_failures.py LOGDIR --expected FILE [--verify-log FILE]
  python3 -I tools/landing/expected_failures.py [LOGDIR] --gate-log RATCHET [--gate-baseline FILE]
        [--gate-results JSON ...] --expected FILE
  ... [--new-as-entries "<reason> | <id>"]                        print the NEW failures as entries
  python3 -I tools/landing/expected_failures.py --validate FILE [--root TREE]
        the file parses, its header states the rule, every ledger id is in TREE's ledger (exit 2 if not)
  python3 -I tools/landing/expected_failures.py --require-empty FILE
        the deploy gate's landing-empty step: exit 1 while FILE has an open entry
  python3 -I tools/landing/expected_failures.py --check            self-test (it also validates the
        repository's docs/landing/expected_failures.txt; gate.sh's landing-tests, at every level and verify)

LOGDIR is one verify run: <VERIFY_PATCH_DIR>/logs/<sha>-<time>/. Its cargo-test.log (libtest's
"test <name> ... ok|FAILED|ignored" lines, also where a native library's stdout split one, the
closing "failures:" list, the "test result:" counts, cargo's "to rerun pass `-p <package> ...`"
lines; cargo-test-shipped.log, a --shipped-pkg run's, is read the same way), web-test.log (vitest's
"FAIL  <file> > ... > <title>" lines and its summary) and gate-integrity.log (the ratchet's BLOCK
lines this patch adds, and a "gate step <name>: ..." line for each step of the gate run that failed
or did not run: step:gate-integrity) are read. For the gate step, the run's scratch also gives HEAD's blocks
(<scratch>/gate-baseline/<sha>.txt) and the patched tree's gate run (<scratch>/gate/runs/
<sha>+tree-<n>/: every block, and each finding's exact key). --gate-log reads a ratchet's output
instead (a gate run's ratchet.log, or `check.py ratchet` run on a scratch tree), with HEAD's blocks
from --gate-baseline (none without it). --verify-log is what verify_patch printed for that run:
with it, a step that failed without a failing test or block (cargo-check, web-lint, ...) is a
failure too, and a LOGDIR of another run is refused.

Every failure in the run is matched against the file's entries:
  NEW       failing, not expected                                  exit 1
  EXPECTED  expected and still failing
  FIXED     expected, and the log shows it ran and passed          delete the entry
  NOT RUN   expected, and the log does not show it ran             never counted as fixed
The last line is the summary each phase-B commit message quotes:
  expected-failures: 0 new, 22 expected still failing, 1 fixed, 0 not run
Exit 0 only with no new failure. Exit 2, with no summary, for a malformed expected file (an
entry without a reason or an id, a malformed test id or id, a duplicate) or a log this reader
cannot account for (its counts or cargo's own package names contradict the parse). An entry's id
is a ledger id (N-05), a task (#139) or a landing plan's planned window (plan:regen2-D1).

Test ids (tools/landing/README.md):
  cargo:<crate>/<target>::<test>        one libtest test
  cargo:<crate>/<target>                a test binary that stopped before its test result (whether
                                        or not it named a failing test), or failed without naming one
  cargo-build:<package> (<target>)      a test target that did not compile (no test ran)
  cargo-run:<what>                      the cargo run itself (stopped early, an unknown error)
  vitest:<file> > <describe> > <title>  one vitest test, as vitest's FAIL line names it
  vitest:<file>                         a test file that failed outside its tests
  vitest-run:<what>                     the vitest run itself (did not finish, unhandled errors)
  gate:<ledger id> <check>: <key>       one gate block (a ratchet BLOCK line, without its message)
  gate:CONFIG <text>                    the ratchet's open.json does not load
  step:<name>                           a verify_patch step that failed with no failing test or
                                        block in its log (with --verify-log, or a gate step that
                                        did not finish)
"""
from __future__ import annotations

import argparse
import datetime
import json
import re
import sys
import unittest
from dataclasses import dataclass, field
from pathlib import Path

HERE = Path(__file__).resolve().parent
CARGO_LOG = "cargo-test.log"
SHIPPED_LOG = "cargo-test-shipped.log"
VITEST_LOG = "web-test.log"
GATE_LOG = "gate-integrity.log"
TEST_STEPS = {"cargo-test": CARGO_LOG, "cargo-test-shipped": SHIPPED_LOG, "web-test": VITEST_LOG,
              "gate-integrity": GATE_LOG}
CARGO_STEPS = ("cargo-test", "cargo-test-shipped")
"""The steps whose logs are cargo test's (read_cargo): verify_patch's cargo-test and, with --shipped-pkg,
cargo-test-shipped (the shipped product crates in their own invocation). Both name tests by the same ids,
so a listed per-test failure is EXPECTED in either."""
OPTIONAL_STEPS = ("cargo-test-shipped",)
"""Steps a verify runs only when asked (--shipped-pkg): the report names them only when the run has them."""


class LogError(Exception):
    """A log this reader cannot account for (exit 2)."""


class ExpectedFileError(Exception):
    """A malformed expected-failures file (exit 2)."""


# ---- test ids and the expected file -------------------------------------------------------

CRATE = re.compile(r"^[A-Za-z0-9_][A-Za-z0-9_-]*$")
LEDGER = re.compile(r"^(?:#\d+|[A-Z][A-Z0-9]*-\d+[A-Za-z0-9]*|plan:[a-z][a-z0-9]*(?:-[A-Za-z0-9]+)*)$")
"""The ids an entry may give: a ledger id (N-05), a task (#139), or a landing plan's planned window
(plan:regen2-D1: a lowercase word, then dash-separated parts of letters and digits)."""
ID_KINDS = "a ledger id (N-05), a task (#139) or a plan (plan:regen2-D1); several: N-05, plan:regen2-D1"
RUN_PREFIXES = ("cargo-build:", "cargo-run:", "vitest-run:", "step:")


def id_error(tid: str) -> str | None:
    """Why `tid` is not a test id of the syntax above, or None."""
    if tid != tid.strip():
        return "leading or trailing space"
    if tid.startswith("cargo:"):
        crate, slash, rest = tid[len("cargo:"):].partition("/")
        target, colons, test = rest.partition("::")
        if not CRATE.match(crate) or not slash:
            return "cargo ids are cargo:<crate>/<target>[::<test>]"
        if not target or re.search(r"\s", target):
            return "a cargo id names its target (src/lib.rs, tests/<name>.rs, doc, ...)"
        if colons and not test:
            return "nothing after '::'"
        return None
    if tid.startswith("vitest:"):
        file = tid[len("vitest:"):].split(" > ", 1)[0]
        if not file or re.search(r"\s", file):
            return "vitest ids are vitest:<file> > <describe> > <title>"
        return None
    if tid.startswith("gate:"):
        if re.match(r"^gate:(?:CONFIG .+|\S+ \S+: \S.*)$", tid):
            return None
        return "gate ids are gate:<ledger id> <check>: <key> (or gate:CONFIG <text>)"
    for prefix in RUN_PREFIXES:
        if tid.startswith(prefix):
            return None if tid[len(prefix):].strip() else f"nothing after {prefix}"
    return "a test id starts with cargo:, vitest:, gate:, " + ", ".join(RUN_PREFIXES)


@dataclass(frozen=True)
class Entry:
    test_id: str
    reason: str
    ledger: str
    line: int

    def text(self) -> str:
        return f"{self.test_id} | {self.reason} | {self.ledger}"


def read_expected(text: str, name: str = "expected file") -> list[Entry]:
    """The entries of an expected-failures file: `<test id> | <reason> | <ledger ids>` per line,
    `#` comment lines and blank lines skipped. Raises ExpectedFileError listing every problem."""
    entries: list[Entry] = []
    errors: list[str] = []
    first: dict[str, int] = {}
    for n, raw in enumerate(text.splitlines(), 1):
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        parts = [p.strip() for p in line.rsplit("|", 2)]
        if len(parts) < 3:
            errors.append(f"{name}:{n}: needs '<test id> | <reason> | <ledger, task or plan id>': {line}")
            continue
        tid, reason, ledger = parts
        if not tid:
            errors.append(f"{name}:{n}: no test id")
            continue
        bad = id_error(tid)
        if bad:
            errors.append(f"{name}:{n}: {tid}: {bad}")
        if not reason:
            errors.append(f"{name}:{n}: {tid}: no reason")
        ids = [x.strip() for x in ledger.split(",")]
        if not ledger:
            errors.append(f"{name}:{n}: {tid}: no ledger, task or plan id")
        elif not all(LEDGER.match(x) for x in ids):
            errors.append(f"{name}:{n}: {tid}: '{ledger}' is not {ID_KINDS}")
        if tid in first:
            errors.append(f"{name}:{n}: {tid}: duplicate of line {first[tid]}")
            continue
        first[tid] = n
        entries.append(Entry(tid, reason, ", ".join(ids), n))
    if errors:
        raise ExpectedFileError("\n".join(errors))
    return entries


OPEN_JSON = Path("docs/audit/2026-11-12/open.json")
"""The ratchet's open findings (tools/gate.sh's OPEN_JSON): its "ledger" field names the ledger."""
RULE = ("each phase-B commit updates this file; phase C's data step deletes", "it ends empty")
"""What the expected-failures file's header must state (its comment lines, read as one text)."""


def ledger_ids(root: Path) -> tuple[set[str], Path]:
    """The ledger ids of the tree at `root`, read as the ratchet reads them: the ledger open.json
    names, through tools/provenance/ratchet.py's ledger_ids (its id column, and the ids ROUTING.md
    routes beside it)."""
    sys.path.insert(0, str(HERE.parent / "provenance"))
    import ratchet  # noqa: E402 (stdlib only, like this tool)
    ledger = root / json.loads((root / OPEN_JSON).read_text()).get("ledger", "")
    return (ratchet.ledger_ids(ledger) if ledger.is_file() else set()), ledger


def file_problems(path: Path, root: Path) -> list[str]:
    """Why the expected-failures file at `path` is not valid for the tree at `root` (none: valid): it
    parses (every entry's test id, reason and id); its header states the rule; every ledger id it
    gives is one of the tree's ledger. Tasks (#139) and plans (plan:regen2-D1) have no registry in
    the tree, so only their form is checked. Run at every gate level and at verify; an entry is
    allowed there (phase B adds them), only the deploy gate's --require-empty refuses one."""
    text = path.read_text()
    try:
        entries = read_expected(text, str(path))
    except ExpectedFileError as e:
        return str(e).splitlines()
    problems = []
    comments = " ".join(line.strip()[1:].strip() for line in text.splitlines() if line.strip().startswith("#"))
    problems += [f"{path}: its header does not state the rule ({s!r})" for s in RULE if s not in comments]
    cited = [(e, x) for e in entries for x in e.ledger.split(", ") if not x.startswith(("#", "plan:"))]
    if cited:
        try:
            known, ledger = ledger_ids(root)
        except (OSError, ValueError, ImportError) as err:
            return problems + [f"{path}: no ledger to check its ledger ids against ({err})"]
        if not known:
            return problems + [f"{path}: the ledger {ledger} has no ids to check its ledger ids against"]
        where = ledger.relative_to(root) if ledger.is_relative_to(root) else ledger
        problems += [f"{path}:{e.line}: {e.test_id}: {x} is not an id of {where}" for e, x in cited if x not in known]
    return problems


def require_empty(path: Path) -> tuple[int, list[str]]:
    """The deploy gate's landing-empty step: no deploy while the expected-failures file has an open
    entry (a landing's phase B does not deploy; phase C's data step leaves the file empty)."""
    entries = read_expected(path.read_text(), str(path))
    if not entries:
        return 0, [f"expected-failures: {path} has no open entry: deploy allowed"]
    return 1, [f"expected-failures: {len(entries)} {'entry' if len(entries) == 1 else 'entries'} open in {path}: no deploy "
               "while any is open (a landing's phase B commits code before its data and does not deploy; phase C's "
               "data step deletes the entries, and the file ends empty)"] + [f"  open  {e.text()}" for e in entries]


# ---- what one step's log shows ----------------------------------------------------------

@dataclass
class StepRun:
    """One test step's log: its failures (id -> what failed), the ids it shows passing, the test
    binaries or files it shows running, and whether the run reached its end. For the gate step:
    `held`, blocks the patched tree still has that were already on HEAD (failing, but not this
    commit's), and `unknown`, blocks on HEAD whose state in the patched tree the run did not keep."""
    name: str
    present: bool = False
    complete: bool = False
    built: bool = True
    failing: dict[str, str] = field(default_factory=dict)
    passing: set[str] = field(default_factory=set)
    ran: set[str] = field(default_factory=set)
    ignored: set[str] = field(default_factory=set)
    stopped: set[str] = field(default_factory=set)
    held: set[str] = field(default_factory=set)
    unknown: set[str] = field(default_factory=set)
    settled: bool = True
    lines: set[str] = field(default_factory=set)
    note: str = ""

    def fail(self, tid: str, what: str) -> None:
        self.failing.setdefault(tid, what)


ANSI = re.compile(r"\x1b\[[0-9;?]*[A-Za-z]")

# cargo test (libtest's pretty output, as verify_patch runs it)
RUNNING = re.compile(r"^\s+Running (unittests )?(\S+) \((.+)\)\s*$")
DOCTESTS = re.compile(r"^\s+Doc-tests (\S+)\s*$")
TEST_LINE = re.compile(r"^test (.+?) \.\.\. (ok|FAILED|ignored\b.*|bench:.*)$")
TEST_OPEN = re.compile(r"^test (.+?) \.\.\. ?$")
TEST_NAMED = re.compile(r"test (.+?) \.\.\.(?: (.*))?$")
"""A test's name anywhere in a line. libtest writes `test <name> ... `, the verdict and the newline as
separate writes, and a native library prints to the same stdout (MuJoCo's warnings), so its text can
land before the name (`WARNINGtest <name> ... `) and between the name and the verdict."""
VERDICT = re.compile(r"^(?:ok|FAILED|ignored\b.*|bench:.*)$")
RESULT = re.compile(r"^test result: (ok|FAILED)\. (\d+) passed; (\d+) failed; (\d+) ignored; (\d+) measured;")
RERUN = re.compile(r"^error: test failed, to rerun pass `(.+)`\s*$")
FAILED_TARGETS = re.compile(r"^error: (\d+) targets? failed:\s*$")
LISTED = re.compile(r"^\s+`(.+)`\s*$")
NO_COMPILE = re.compile(r"^error: could not compile `([^`]+)`(?: \(([^)]*)\))?")
SELECTOR = re.compile(r"^-p (\S+) --(lib|doc|bin|test|bench|example)(?: (\S+))?$")
MODE = re.compile(r" - (?:should panic|compile fail|compile)$")
DEPS_HASH = re.compile(r"-[0-9a-f]{16}$")
RANK = {"lib": 0, "bin": 1, "test": 2, "bench": 3, "example": 4}


@dataclass
class Group:
    """The test binaries of one package, as cargo runs them: the lib, then the bins, then the
    integration tests (packages in name order). Named after its lib crate, or, without a lib,
    after its first binary."""
    name: str
    has_lib: bool
    rank: int = 0
    srcs: set[str] = field(default_factory=set)
    packages: set[str] = field(default_factory=set)


@dataclass
class Unit:
    group: Group
    target: str
    kind: str
    stem: str
    line: int
    passed: list[str] = field(default_factory=list)
    failed: list[str] = field(default_factory=list)
    ignored: list[str] = field(default_factory=list)
    listed: list[str] = field(default_factory=list)
    candidate: list[str] = field(default_factory=list)
    collecting: bool = False
    result: tuple[str, int, int, int] | None = None
    rerun: str | None = None
    pending: str | None = None
    pending_line: int = 0
    split: list[int] = field(default_factory=list)
    unaccounted: list[str] = field(default_factory=list)
    phase: str = "tests"

    @property
    def binary(self) -> str:
        return f"cargo:{self.group.name}/{self.target}"

    def record(self, name: str, status: str) -> None:
        name = MODE.sub("", name.rstrip())
        if status == "ok" or status.startswith("bench:"):
            self.passed.append(name)
        elif status == "FAILED":
            self.failed.append(name)
        else:
            self.ignored.append(name)

    def settle(self, n: int, before: str) -> None:
        """Line `n` ends the search for the pending test's verdict: without one, the log does not account
        for that test, and check_cargo refuses it."""
        if self.pending is not None:
            self.unaccounted.append(f"line {self.pending_line}: {self.binary}: test {self.pending} has no verdict "
                                    f"(ok, FAILED or ignored) before {before} on line {n}")
            self.pending = None

    def feed(self, line: str, n: int) -> None:
        """One line of this binary's output (line `n` of the log), between its Running line and the next.
        A test's verdict is on its name line or a later line, before the next `test ` line, the failures
        list or the test result. A name line split by other output (TEST_NAMED) is read the same way."""
        if self.phase == "tests":
            if line == "failures:":
                self.settle(n, "the failures list")
                self.phase, self.candidate, self.collecting = "failures", [], True
                return
            m = TEST_LINE.match(line)
            if m:
                self.settle(n, "the next test")
                self.record(m.group(1), m.group(2))
                return
            m = TEST_OPEN.match(line)
            if m:
                self.settle(n, "the next test")
                self.pending, self.pending_line = m.group(1), n
                return
            if self.pending and (line in ("ok", "FAILED") or line.startswith("ignored")):
                self.record(self.pending, line)
                self.pending = None
                return
            named = split_names(line)
            if len(named) > 1:
                self.settle(n, "the next test")
                self.unaccounted.append(f"line {n}: {self.binary}: other output split a test line, and the line "
                                        f"could name {len(named)} tests ({' / '.join(name for name, _ in named)})")
                return
            if named:
                self.settle(n, "the next test")
                name, rest = named[0]
                self.split.append(n)
                if VERDICT.match(rest or ""):
                    self.record(name, rest)
                else:
                    self.pending, self.pending_line = name, n
                return
            if line.startswith("test ") and not RESULT.match(line):
                self.settle(n, "the next test line")
        elif self.phase == "failures":
            # Captured output of the failing tests, then the closing list: the last "failures:"
            # block before "test result:" is the list (four-space-indented names).
            if line == "failures:":
                self.candidate, self.collecting = [], True
                return
            if self.collecting and line.startswith("    ") and line.strip():
                self.candidate.append(line.strip())
                return
            self.collecting = False
        m = RESULT.match(line)
        if m and self.phase != "done":
            self.result = (m.group(1), int(m.group(2)), int(m.group(3)), int(m.group(4)))
            self.listed = list(self.candidate)
            if self.phase == "tests":
                self.settle(n, "its test result")
                self.phase = "done"


def split_names(line: str) -> list[tuple[str, str | None]]:
    """Each (name, rest of the line) that a `test <name> ... ` starting anywhere in `line` gives: one for a
    name line that other output split, more when the line cannot be attributed to one test."""
    return [m.groups() for at in re.finditer("test ", line) for m in [TEST_NAMED.match(line, at.start())] if m]


def new_unit(m: re.Match, n: int, group: Group | None) -> tuple[Unit, Group]:
    unittests, src, path = m.groups()
    stem = DEPS_HASH.sub("", Path(path).name)
    if unittests:
        kind = "lib" if src == "src/lib.rs" else "bin"
    else:
        kind = "bench" if src.startswith("benches/") else "example" if src.startswith("examples/") else "test"
    rank = RANK[kind]
    if kind == "lib" or group is None or rank < group.rank or src in group.srcs:
        group = Group(stem, kind == "lib")
    group.rank = rank
    group.srcs.add(src)
    return Unit(group, src, kind, stem, n), group


def read_cargo(text: str) -> StepRun:
    """The cargo-test step's log (cargo test --no-fail-fast, libtest's pretty output)."""
    run = StepRun("cargo-test", present=True)
    units: list[Unit] = []
    group: Group | None = None
    doc_groups: dict[str, Group] = {}
    cur: Unit | None = None
    build_errors: list[str] = []
    other_errors: list[tuple[bool, str]] = []
    listed: list[str] | None = None
    n_listed = 0
    for n, raw in enumerate(text.splitlines(), 1):
        line = ANSI.sub("", raw).rstrip()
        if listed is not None:
            m = LISTED.match(line)
            if m:
                listed.append(m.group(1))
            continue
        m = RUNNING.match(line)
        if m:
            cur, group = new_unit(m, n, group)
            units.append(cur)
            continue
        m = DOCTESTS.match(line)
        if m:
            crate = m.group(1)
            g = doc_groups.setdefault(crate, Group(crate, True))
            cur = Unit(g, "doc", "doc", crate, n)
            units.append(cur)
            continue
        m = FAILED_TARGETS.match(line)
        if m:
            listed, n_listed, cur = [], int(m.group(1)), None
            continue
        m = RERUN.match(line)
        if m and cur is not None:
            cur.rerun, cur.phase = m.group(1), "done"
            continue
        if cur is None or cur.phase == "done":
            m = NO_COMPILE.match(line)
            if m:
                build_errors.append(f"{m.group(1)} ({m.group(2) or 'target'})")
            elif line.startswith("error:"):
                other_errors.append((cur is None and not units, line))
            continue
        cur.feed(line, n)

    check_cargo(units, listed, n_listed)
    if build_errors:
        run.built = False
        for what in build_errors:
            run.fail(f"cargo-build:{what}", "did not compile: no cargo test ran")
    # Before the first test binary, an "error:" line is the compiler's when a target did not compile.
    for before_tests, line in other_errors:
        if not (before_tests and build_errors):
            run.fail(f"cargo-run:{line[len('error:'):].strip()}", "cargo stopped with this error")
    for u in units:
        run.ran.add(u.binary)
        failed = list(dict.fromkeys(u.failed + u.listed))
        for name in failed:
            run.fail(f"{u.binary}::{name}", "FAILED")
        run.passing |= {f"{u.binary}::{name}" for name in u.passed}
        run.ignored |= {f"{u.binary}::{name}" for name in u.ignored}
        if u.result is None:
            # Always NEW, failing tests named or not: only an entry for the binary's own id covers it.
            run.stopped.add(u.binary)
            run.fail(u.binary, "the binary stopped before its test result"
                     + (f" (cargo: rerun with {u.rerun})" if u.rerun else ""))
        elif u.rerun and not failed:
            run.fail(u.binary, f"failed without a failing test (cargo: rerun with {u.rerun})")
        else:
            run.passing.add(u.binary)
    if units and not build_errors:
        if any(u.rerun for u in units) and listed is None:
            run.fail("cargo-run:no list of failed targets", "the log ends before cargo's list of failed targets: the run stopped early")
        elif not any(u.rerun for u in units) and not any(u.kind == "doc" for u in units):
            run.fail("cargo-run:no doc tests", "the log ends before the doc tests: the run stopped early")
    elif not units and not build_errors:
        run.fail("cargo-run:no test binary ran", "no test binary ran")
    run.complete = bool(units) and not build_errors and not any(t.startswith("cargo-run:") for t in run.failing) \
        and not run.stopped
    run.note = f"{len(units)} test binaries, {sum(len(u.passed) for u in units)} tests passed"
    split = [n for u in units for n in u.split]
    if split:
        s = "s" if len(split) > 1 else ""
        run.note += f"; {len(split)} test line{s} split by other output (line{s} {', '.join(map(str, split))})"
    return run


def check_cargo(units: list[Unit], listed: list[str] | None, n_listed: int) -> None:
    """The parse against what cargo and libtest say themselves: every test line has its verdict, each
    binary's test result counts (libtest's own, the truth the named tests must add up to), and every
    rerun hint's package and target against the binary's place in the log."""
    owner: dict[str, int] = {}
    libs = {u.group.name for u in units if u.group.has_lib}
    for u in units:
        where = f"line {u.line}: {u.binary}"
        if u.unaccounted:
            raise LogError(f"{u.unaccounted[0]}: the log does not account for it")
        failed = set(u.failed) | set(u.listed)
        if u.result:
            status, p, f, i = u.result
            if (len(set(u.passed)), len(failed), len(set(u.ignored))) != (p, f, i):
                raise LogError(f"{where}: the log names {len(set(u.passed))} passed, {len(failed)} failed, "
                               f"{len(set(u.ignored))} ignored tests; its test result says {p}, {f}, {i}")
            if set(u.passed) & failed:
                raise LogError(f"{where}: {sorted(set(u.passed) & failed)[0]} both passed and failed")
            if (status == "ok") != (not failed):
                raise LogError(f"{where}: test result {status} with {len(failed)} failing tests named")
        if not u.rerun:
            continue
        m = SELECTOR.match(u.rerun)
        if not m:
            raise LogError(f"{where}: cannot read cargo's rerun hint `{u.rerun}`")
        package, kind, name = m.groups()
        if kind != u.kind or (name is not None and name.replace("-", "_") != u.stem):
            raise LogError(f"{where}: cargo names it `{u.rerun}`, the log's Running line a {u.kind} {u.stem}")
        if u.group.has_lib:
            if package.replace("-", "_") != u.group.name:
                raise LogError(f"{where}: cargo says it belongs to package {package}; the order of the log put it "
                               f"under crate {u.group.name}")
        else:
            u.group.packages.add(package)
            if len(u.group.packages) > 1 or owner.setdefault(package, id(u.group)) != id(u.group) \
                    or package.replace("-", "_") in libs:
                raise LogError(f"{where}: cargo names package {package}, which the order of the log does not "
                               f"place in one group without a lib")
    if listed is not None:
        hinted = [u.rerun for u in units if u.rerun]
        if len(listed) != n_listed or sorted(listed) != sorted(hinted):
            raise LogError(f"cargo lists {n_listed} failed target(s) ({', '.join(listed)}); the log's binaries "
                           f"name {len(hinted)} ({', '.join(hinted)})")


# vitest (its default reporter, not a TTY)
V_FAIL = re.compile(r"^ FAIL  (.+?)\s*$")
V_SUITE = re.compile(r"^(.*?) \[ (.+?) \]$")
V_BLOCK = re.compile(r"^⎯+ (Failed Tests|Failed Suites|Unhandled Errors?)(?: (\d+))? ⎯+\s*$")
V_COUNTS = r"(no tests|\d+ \w+(?: \| \d+ \w+)*(?: \(\d+\))?)"
V_FILES = re.compile(r"^\s+Test Files\s+" + V_COUNTS + r"\s*$")
V_TESTS = re.compile(r"^\s+Tests\s+" + V_COUNTS + r"\s*$")
V_ERRORS = re.compile(r"^\s+Errors\s+(\d+) errors?\b")


def vitest_counts(summary: str) -> dict[str, int]:
    """'3 failed | 1051 passed | 1 skipped (1055)' -> {'failed': 3, 'passed': 1051, 'skipped': 1}."""
    summary = re.sub(r"\s*\(\d+\)$", "", summary)
    out = {}
    for part in summary.split("|"):
        m = re.match(r"^\s*(\d+) (\w+)\s*$", part)
        if m:
            out[m.group(2)] = int(m.group(1))
    return out


def read_vitest(text: str) -> StepRun:
    """The web-test step's log (npx vitest run, the default reporter). It names failing tests
    only: a test it does not name either passed or did not run, so no vitest test shows as passing."""
    run = StepRun("web-test", present=True)
    block = ""
    headers: dict[str, int] = {}
    tests: list[str] = []
    suites: list[tuple[str, str]] = []
    files_summary: dict[str, int] | None = None
    tests_summary: dict[str, int] | None = None
    errors = 0
    for raw in text.splitlines():
        line = ANSI.sub("", raw).rstrip()
        m = V_BLOCK.match(line)
        if m:
            block = m.group(1)
            headers[block] = int(m.group(2) or 0)
            continue
        m = V_FAIL.match(line)
        if m:
            name = m.group(1)
            s = V_SUITE.match(name)
            if block == "Failed Suites" or (block != "Failed Tests" and s):
                suites.append((s.group(1), s.group(2)) if s else (name, name.split(" > ", 1)[0]))
            else:
                tests.append(name)
            continue
        m = V_FILES.match(line)
        if m:
            files_summary = vitest_counts(m.group(1))
            continue
        m = V_TESTS.match(line)
        if m:
            tests_summary = vitest_counts(m.group(1))
            continue
        m = V_ERRORS.match(line)
        if m:
            errors = int(m.group(1))
    tests = list(dict.fromkeys(tests))
    suites = list(dict.fromkeys(suites))
    if tests_summary is None and files_summary is None:
        run.fail("vitest-run:no summary", "the log has no Test Files or Tests summary: the run did not finish")
        for name in tests:
            run.fail(f"vitest:{name}", "FAIL")
        return run
    failed = (tests_summary or {}).get("failed", 0)
    if len(tests) != failed or headers.get("Failed Tests", failed) != failed:
        raise LogError(f"web-test: the log names {len(tests)} failing tests; vitest counts {failed}"
                       f" (Failed Tests {headers.get('Failed Tests', '-')})")
    if len(suites) != headers.get("Failed Suites", 0):
        raise LogError(f"web-test: the log names {len(suites)} failing suites; vitest counts {headers.get('Failed Suites', 0)}")
    files = {t.split(" > ", 1)[0] for t in tests} | {f for _, f in suites}
    if files_summary is not None and len(files) != files_summary.get("failed", 0):
        raise LogError(f"web-test: the log names {len(files)} failing files; vitest counts {files_summary.get('failed', 0)}")
    for name in tests:
        run.fail(f"vitest:{name}", "FAIL")
    for name, _ in suites:
        run.fail(f"vitest:{name}", "failed outside its tests: did not load, or a hook failed")
    if errors or "Unhandled Errors" in headers or "Unhandled Error" in headers:
        run.fail("vitest-run:unhandled errors", f"{errors or 'some'} unhandled error(s): vitest fails the run")
    run.ran = files
    run.complete = True
    t = tests_summary or {}
    run.note = f"{t.get('passed', 0)} tests passed, {t.get('skipped', 0)} skipped, {failed} failed"
    return run


# the gate step (verify_patch's gate-integrity: the gate's integrity and clones checks, then the ratchet;
# its sync checks are steps of their own, SYNC_STEPS)
G_HEAD = re.compile(r"^HEAD already blocks on (\d+) line\(s\); this patch adds (\d+)\s*$")
G_LINE = re.compile(r"^(?:BLOCK|CONFIG)\s")
G_BLOCK = re.compile(r"^BLOCK\s+(\S+) (\S+): (.+)$")
G_STEP_FAILED = re.compile(r"^gate step ([a-z][a-z0-9-]*): (.+)$")
"""verify_patch's line for a step of the gate run that failed or did not run (integrity, clones, the
ratchet: gate-integrity's), which fails the gate step whatever blocks it adds."""
SYNC_STEPS =("perception-sync", "humans-sync", "devices-sync")
"""verify_patch's sync steps (its SYNC_STEPS): the gate's cheap sync checks, each a verify step with
its own log and line, read as ordinary steps (step:perception-sync, ...). Where a run has their logs,
their gate lines are theirs, not gate-integrity's."""


def separate_steps(logdir: Path) -> set[str]:
    """The sync steps of a run whose gate lines are not gate-integrity's: those its HEAD baseline's
    first line names (`# gate steps: integrity,clones,perception-sync,...`), or, for a baseline from
    before that line, those with a step log of their own."""
    scratch, sha = logdir.parent.parent, logdir.name.split("-", 1)[0]
    found = sorted((scratch / "gate-baseline").glob(f"{sha}*.txt"))
    first = (found[0].read_text().splitlines() or [""])[0] if len(found) == 1 else ""
    if first.startswith("# gate steps: "):
        return set(first[len("# gate steps: "):].split(",")) & set(SYNC_STEPS)
    return {s for s in SYNC_STEPS if (logdir / f"{s}.log").is_file()}


def own_lines(logdir: Path, lines: list[str]) -> list[str]:
    """The gate-integrity step's lines of a run: without the separate sync steps' lines."""
    own = separate_steps(logdir)
    return [line for line in lines if not ((m := G_BLOCK.match(line)) and m.group(2) in own)]


def gate_id(line: str, keys: dict[str, str] | None = None) -> str:
    """`gate:<ledger id> <check>: <key>` of a ratchet line `BLOCK   <id> <check>: <key>: <message> (<why>)`:
    the finding's stable part. The message (counts, line numbers, paths) and the ratchet's reason
    are left out. The key is the finding's own when `keys` has it (from the gate run's results),
    else the text up to the first ': ' after the check. `CONFIG  <text>` is `gate:CONFIG <text>`."""
    if line.startswith("CONFIG"):
        return "gate:CONFIG " + line[len("CONFIG"):].strip()
    m = G_BLOCK.match(line)
    if not m:
        raise LogError(f"cannot read the gate line: {line}")
    fid, check, rest = m.groups()
    key = (keys or {}).get(line) or rest.split(": ", 1)[0]
    return f"gate:{fid} {check}: {key}"


def gate_lines(text: str) -> list[str]:
    return sorted({ANSI.sub("", raw).rstrip() for raw in text.splitlines() if G_LINE.match(raw)})


def finding_keys(results: list[Path], lines: list[str]) -> dict[str, str]:
    """Each BLOCK line's exact key, from the results the ratchet read: the ratchet prints
    `BLOCK   {id} {check}: {key}: {message} ({why})`, so the finding whose prefix a line starts with is its own."""
    prefixes: list[tuple[str, str]] = []
    for path in results:
        try:
            doc = json.loads(path.read_text())
        except (OSError, ValueError):
            continue
        for f in doc.get("findings", []):
            prefixes.append((f"BLOCK   {f['id']} {f['check']}: {f['key']}: {f['message']} (", f["key"]))
    keys = {}
    for line in lines:
        found = {key for prefix, key in prefixes if line.startswith(prefix)}
        if len(found) == 1:
            keys[line] = found.pop()
    return keys


def gate_scratch(logdir: Path) -> tuple[str, list[str] | None, Path | None]:
    """The verify's short sha, HEAD's blocks (<scratch>/gate-baseline/<sha>.txt) and the patched tree's
    gate run: verify_patch runs the tree's gate in <scratch>/gate, which writes runs/<sha>+tree-<n>/ (a
    baseline run, when HEAD had none yet, comes before the patch). It is the one run whose summary was
    last written after every earlier step's log (with none, a second after the log dir's own time,
    <sha>-HHMMSS: verify_patch names it after the baseline run) and before the gate step's own."""
    scratch, sha = logdir.parent.parent, logdir.name.split("-", 1)[0]
    found = sorted((scratch / "gate-baseline").glob(f"{sha}*.txt"))
    baseline = gate_lines(found[0].read_text()) if len(found) == 1 else None
    hi = (logdir / GATE_LOG).stat().st_mtime
    # The steps before the gate step; the sync steps' logs come after it.
    before = [m for m in (p.stat().st_mtime for p in logdir.glob("*.log") if p.name != GATE_LOG) if m <= hi]
    named = re.match(r"^[0-9a-f]+-(\d\d)(\d\d)(\d\d)$", logdir.name)
    if before:
        lo = max(before)
    elif named:
        end = datetime.datetime.fromtimestamp(hi)
        start = end.replace(hour=int(named.group(1)), minute=int(named.group(2)), second=int(named.group(3)),
                            microsecond=0)
        if start > end:
            start -= datetime.timedelta(days=1)
        lo = start.timestamp() + 1
    else:
        return sha, baseline, None
    runs = [r for r in sorted((scratch / "gate" / "runs").glob(f"{sha}+tree-*"))
            if (r / "summary.txt").is_file() and lo <= (r / "summary.txt").stat().st_mtime <= hi]
    return sha, baseline, runs[0] if len(runs) == 1 else None


def run_results(rundir: Path) -> list[Path]:
    listing = rundir / "results.list"
    return [rundir / Path(p).name for p in listing.read_text().split()] if listing.is_file() else []


def gate_step(added: list[str], on_head: int | None, baseline: list[str] | None, full: list[str] | None,
              results: list[Path], where: str) -> StepRun:
    """The gate step's verdict. A block already on HEAD (verify_patch's baseline) is not this commit's;
    with the patched tree's every block (`full`) it is still failing while the tree has it, else whether
    it still fails is unknown. A block in neither the patched tree nor HEAD passes.

    An id is one finding. Two lines that give one id within one set (HEAD's baseline, the patched tree's
    blocks `full`, or the blocks this commit adds) are refused. A line on HEAD's baseline and a line of
    the patched tree (`full`, or the added blocks without it) that give one id are one finding whose
    message changed, scored on the tree's line (B43: hitch.rs's "input sha256 does not match" on HEAD,
    "input does not exist" in the tree). Its text is not on HEAD's baseline, so it is a block this
    commit adds (verify_patch's comm -13 lists it; `new` is `full` less the baseline): failing under its
    id, EXPECTED with an entry for that id, else NEW. It is never held, which only a line already on
    HEAD's baseline is."""
    run = StepRun("gate-integrity", present=True, complete=True)
    if baseline is not None and on_head is not None and len(baseline) != on_head:
        raise LogError(f"{where}: the gate step says HEAD blocks on {on_head} line(s); its baseline file has {len(baseline)}")
    if full is not None and not set(added) <= set(full):
        raise LogError(f"{where}: the gate step's blocks are not all in the gate run's ratchet output")
    new = added
    if full is not None and baseline is not None:
        # verify_patch's rule (comm -13 HEAD's blocks against the tree's), without gate.sh's 40 printed lines
        new = sorted(set(full) - set(baseline))
        if not set(added) <= set(new):
            raise LogError(f"{where}: a block the gate step adds is on HEAD's baseline")
    keys = finding_keys(results, sorted(set(full or added) | set(baseline or [])))
    # One id per line within each set; across HEAD's baseline and the tree, one id is a changed message.
    for lines, which in [(baseline or [], "HEAD's baseline"), (full or [], "the patched tree's blocks"),
                         (new, "the blocks this commit adds")]:
        ids: dict[str, str] = {}
        for line in sorted(set(lines)):
            tid = gate_id(line, keys)
            if ids.setdefault(tid, line) != line:
                raise LogError(f"{where}: two gate lines give the id {tid}: {ids[tid]} / {line} (both in {which})")
    for line in new:
        tid = gate_id(line, keys)
        body = line.split(None, 1)[1] if " " in line else line
        start = tid[len("gate:"):] + ": "
        run.fail(tid, body[len(start):] if body.startswith(start) else body)
    if full is not None:
        run.held = {gate_id(line, keys) for line in full} - set(run.failing)
    else:
        run.unknown = {gate_id(line, keys) for line in baseline or []} - set(run.failing)
        # Without HEAD's blocks, a block this commit does not add may still be on HEAD.
        run.settled = baseline is not None
    run.lines = set(added)
    run.note = (f"this commit adds {len(new)} block(s); HEAD has {len(baseline) if baseline is not None else '?'}"
                + (f"; the patched tree has {len(full)}" if full is not None
                   else "; the patched tree's gate run was not found, so a block already on HEAD cannot show as FIXED"))
    return run


def read_gate(logdir: Path) -> StepRun:
    """LOGDIR's gate step: gate-integrity.log ("HEAD already blocks on N line(s); this patch adds M", then
    those M lines), HEAD's baseline and the patched tree's gate run from the same scratch."""
    path = logdir / GATE_LOG
    if not path.is_file():
        return StepRun("gate-integrity")
    text = path.read_text(errors="replace")
    head = next((m for m in map(G_HEAD.match, text.splitlines()) if m), None)
    if head is None:
        run = StepRun("gate-integrity", present=True)
        first = next((line.strip() for line in text.splitlines() if line.strip()), "an empty log")
        run.fail("step:gate-integrity", f"the gate step did not finish: {first[:200]}")
        return run
    added = gate_lines(text)
    if len(added) != int(head.group(2)):
        raise LogError(f"{path}: says this patch adds {head.group(2)} line(s) and lists {len(added)}")
    _, baseline, rundir = gate_scratch(logdir)
    baseline = own_lines(logdir, baseline) if baseline is not None else None
    if baseline is None and int(head.group(1)) == 0:
        baseline = []
    full = results = None
    if rundir is not None:
        ratchet = rundir / "ratchet.log"
        full = own_lines(logdir, gate_lines(ratchet.read_text(errors="replace"))) if ratchet.is_file() else []
        results = run_results(rundir)
        if not set(added) <= set(full):
            full = results = None     # another run than this step's
    run = gate_step(added, int(head.group(1)), baseline, full, results or [], str(path))
    if rundir is not None and full is not None:
        run.note += f" ({rundir})"
    failed = [m.group(0) for m in map(G_STEP_FAILED.match, text.splitlines()) if m]
    if failed:
        # A step of the gate run failed or did not run: the gate step fails whatever blocks it adds,
        # so an expected block never hides it.
        run.fail("step:gate-integrity", "; ".join(failed))
    return run


def read_gate_log(ratchet: Path, baseline: Path | None, results: list[Path]) -> StepRun:
    """A ratchet's output read as the patched tree's gate step (--gate-log): every BLOCK line not on
    HEAD's (--gate-baseline: BLOCK lines, a baseline file or HEAD's own ratchet output) is this commit's."""
    full = gate_lines(ratchet.read_text(errors="replace"))
    base = gate_lines(baseline.read_text(errors="replace")) if baseline else []
    return gate_step(sorted(set(full) - set(base)), None, base, full, results, str(ratchet))


# verify_patch's own output
V_STEP = re.compile(r"^  (ok|FAIL)  +([a-z][a-z0-9-]*)(?: \(log: (.+)\))?\s*$")
V_HEAD = re.compile(r"^verify_patch: HEAD (\S+) \+ ")
V_END = re.compile(r"^verify_patch: (PASS|FAIL)\s*$")


GATE_LINES = "gate-lines.txt"
"""verify_patch's record of the patched tree's one gate run in the log dir: every BLOCK/CONFIG line."""


def sync_lines(logdir: Path, step: str) -> list[str] | None:
    """The patched tree's own lines for sync step `step`, chosen as verify_patch's step_lines chooses
    them: the BLOCK lines of gate-lines.txt whose check is the step's name. None when the run has no
    readable gate-lines.txt."""
    try:
        text = (logdir / GATE_LINES).read_text(errors="replace")
    except OSError:
        return None
    return [line for line in gate_lines(text) if (m := G_BLOCK.match(line)) and m.group(2) == step]


def sync_step_ok(run: StepRun, logdir: Path, step: str) -> None:
    """A sync step that printed ok: it added no block to HEAD's, which says nothing about whether the
    patched tree still fails the sync. That comes from the tree's own gate run (gate-lines.txt): with
    any line of the step, the tree still fails it (failing, but already on HEAD: never this commit's
    NEW); with none, the step passes; with no gate-lines.txt, it is not known (never fixed)."""
    tid = f"step:{step}"
    lines = sync_lines(logdir, step)
    if lines is None:
        run.unknown.add(tid)
    elif lines:
        run.held.add(tid)
    else:
        run.passing.add(tid)


def read_verify(text: str, logdir: Path, steps: dict[str, StepRun]) -> StepRun:
    """verify_patch's output for the run whose logs are `logdir`: a failing step is a failure,
    unless it is a test or gate step whose log names the failing tests or blocks."""
    run = StepRun("verify", present=True)
    seen: dict[str, str] = {}
    head = end = None
    for raw in text.splitlines():
        line = ANSI.sub("", raw).rstrip()
        m = V_HEAD.match(line)
        if m:
            head = m.group(1)
            continue
        m = V_END.match(line)
        if m:
            end = m.group(1)
            continue
        m = V_STEP.match(line)
        if not m:
            continue
        status, name, log = m.groups()
        seen[name] = status
        if log and Path(log).parent.resolve() != logdir.resolve():
            raise LogError(f"the verify log's {name} step wrote {log}, not into {logdir}: another run")
    if head and not logdir.name.startswith(head + "-"):
        raise LogError(f"the verify ran on HEAD {head}; {logdir.name} is a log dir of another HEAD")
    for name, status in seen.items():
        test = steps.get(name)
        if test is not None and not test.present:
            raise LogError(f"the verify ran {name}, but {logdir} has no {TEST_STEPS[name]}")
        if status == "ok":
            if test is not None and test.failing:
                raise LogError(f"the verify says {name} ok, but its log shows {next(iter(test.failing))} failing")
            if name in SYNC_STEPS:
                sync_step_ok(run, logdir, name)
            else:
                run.passing.add(f"step:{name}")
        elif test is None or not test.failing:
            run.fail(f"step:{name}", "the step failed" + (" without a failing test or block in its log" if test else ""))
    # The gate step's tail in this output (at most 20 lines) against its full log.
    gate = steps.get("gate-integrity")
    # Every gate line the output shows (the steps' tails) is one this run's step logs have.
    written = set().union(*(gate_lines(p.read_text(errors="replace")) for p in logdir.glob("*.log")))
    if gate is not None and gate.present and not set(gate_lines(text)) <= gate.lines | written:
        raise LogError(f"the verify log shows gate lines that {logdir}'s step logs do not have: another run")
    # A verify that stopped mid-step wrote that step's log but not its line.
    for name, test in steps.items():
        if test.present and name not in seen and end is not None:
            raise LogError(f"{logdir} has {TEST_STEPS[name]}, but the verify log has no {name} step: another run")
    if end is None:
        run.fail("step:verify_patch", "no 'verify_patch: PASS' or 'FAIL' line: the verify did not finish")
    else:
        run.passing.add("step:verify_patch")
    run.complete = end is not None
    run.ran = {f"step:{n}" for n in seen}
    return run


# ---- the three-way diff ----------------------------------------------------------------

@dataclass
class Verdict:
    new: list[tuple[str, str]]
    still: list[Entry]
    fixed: list[Entry]
    not_run: list[tuple[Entry, str]]

    @property
    def ok(self) -> bool:
        return not self.new

    def summary(self) -> str:
        return (f"expected-failures: {len(self.new)} new, {len(self.still)} expected still failing, "
                f"{len(self.fixed)} fixed, {len(self.not_run)} not run")


def why_not_run(tid: str, runs: dict[str, StepRun], verify: StepRun | None) -> str:
    cargo, vitest, gate = runs["cargo-test"], runs["web-test"], runs["gate-integrity"]
    if tid.startswith("gate:"):
        if not gate.present:
            return "this run has no gate step (verify_patch --no-gate?)"
        if not gate.complete:
            return "the gate step did not finish"
        if tid in gate.unknown:
            return ("already on HEAD (verify_patch's baseline), and the patched tree's gate run was not found, "
                    "so whether the tree still blocks on it is not known")
        return "HEAD's gate baseline was not found, so this block may still be on HEAD"
    if tid.startswith("cargo"):
        if not cargo.present:
            return "this run has no cargo-test log (verify_patch --no-cargo?)"
        if not cargo.built:
            return "the tests did not compile"
        if tid.startswith("cargo:"):
            binary = tid.split("::", 1)[0]
            if binary not in cargo.ran:
                return "its test binary did not run"
            if tid in cargo.ignored:
                return "ignored in this run"
            if binary in cargo.stopped:
                return "its test binary stopped before naming it"
            return "its test binary ran without it (renamed or removed?)"
        return "the cargo run did not finish"
    if tid.startswith("vitest"):
        if not vitest.present:
            return "this run has no web-test log (the patch touches no web/ file)"
        if not vitest.complete:
            return "the vitest run did not finish"
        file = tid[len("vitest:"):].split(" > ", 1)[0]
        if f"vitest:{file}" in vitest.failing:
            return "its file failed outside its tests"
        return ("not failing in a finished vitest run, but vitest's default reporter names failing tests only, "
                f"so the log cannot show it passed (confirm: cd web && npx vitest run {file}, then delete the entry)")
    if verify is None:
        return "no --verify-log given"
    if tid in verify.unknown:
        return (f"the step printed ok (it added no block), but the run has no readable {GATE_LINES}, so whether "
                "the patched tree still fails the sync is not known")
    return "no such step in this verify"


def judge(entries: list[Entry], runs: dict[str, StepRun], verify: StepRun | None) -> Verdict:
    cargo, vitest, gate = runs["cargo-test"], runs["web-test"], runs["gate-integrity"]
    failing: dict[str, str] = {}
    passing: set[str] = set()
    held: set[str] = set()       # failing in the tree, but already on HEAD: never this commit's NEW
    for run in (*runs.values(), verify):
        if run is not None:
            for tid, what in run.failing.items():
                failing.setdefault(tid, what)
            passing |= run.passing
            held |= run.held
    expected = {e.test_id for e in entries}
    new = [(tid, what) for tid, what in failing.items() if tid not in expected]
    still, fixed, not_run = [], [], []
    for e in entries:
        tid = e.test_id
        run_level = (tid.startswith(("cargo-build:", "cargo-run:")) and cargo.complete) or \
                    (tid.startswith("vitest-run:") and vitest.complete)
        gate_passes = tid.startswith("gate:") and gate.present and gate.complete and gate.settled \
            and tid not in gate.unknown
        if tid in failing or tid in held:
            still.append(e)
        elif tid in passing or run_level or gate_passes:
            fixed.append(e)
        else:
            not_run.append((e, why_not_run(tid, runs, verify)))
    return Verdict(new, still, fixed, not_run)


def read_step(logdir: Path | None, name: str) -> StepRun:
    path = logdir / TEST_STEPS[name] if logdir else None
    if path is None or not path.is_file():
        return StepRun(name)
    if name == "gate-integrity":
        return read_gate(logdir)
    text = path.read_text(errors="replace")
    return read_cargo(text) if name in CARGO_STEPS else read_vitest(text)


def report(logdir: Path | None, expected: Path, verify_log: Path | None, gate_log: Path | None = None,
           gate_baseline: Path | None = None, gate_results: list[Path] = ()) -> tuple[list[str], Verdict]:
    entries = read_expected(expected.read_text(), str(expected))
    runs = {name: read_step(logdir, name) for name in TEST_STEPS}
    if gate_log:
        runs["gate-integrity"] = read_gate_log(gate_log, gate_baseline, list(gate_results))
    verify = read_verify(verify_log.read_text(errors="replace"), logdir, runs) if verify_log else None
    v = judge(entries, runs, verify)
    out = [f"expected-failures: {logdir or gate_log} against {expected} ({len(entries)} entries)"]
    for name, run in runs.items():
        if name in OPTIONAL_STEPS and not run.present:
            continue
        source = f" (from {gate_log})" if gate_log and name == "gate-integrity" else ""
        out.append(f"  {name}: {run.note or 'ran'}{source}" if run.present else f"  {name}: no {TEST_STEPS[name]}")
    out += [f"NEW       {tid}  ({what})" for tid, what in v.new]
    out += [f"FIXED     {e.text()}  -- passed in this run: delete the entry" for e in v.fixed]
    out += [f"NOT RUN   {e.text()}  -- {why}" for e, why in v.not_run]
    out += [f"EXPECTED  {e.text()}" for e in v.still]
    if verify_log is None:
        out.append("note: no --verify-log: a failing step other than cargo-test, web-test and the gate step is not seen")
    out.append(v.summary())
    return out, v


def entry_lines(verdict: Verdict, spec: str) -> list[str]:
    """--new-as-entries: each NEW failure as an expected-file line with the given reason and ledger id."""
    reason, bar, ledger = (p.strip() for p in spec.rpartition("|"))
    ids = [x.strip() for x in ledger.split(",")]
    if not bar or not reason or not all(LEDGER.match(x) for x in ids):
        raise ExpectedFileError(f"--new-as-entries needs '<reason> | <id>', the id {ID_KINDS}; not: {spec}")
    return [f"{tid} | {reason} | {', '.join(ids)}" for tid, _ in verdict.new]


def self_test() -> int:
    sys.path.insert(0, str(HERE))
    suite = unittest.defaultTestLoader.discover(str(HERE), pattern="test_*.py", top_level_dir=str(HERE))
    ok = unittest.TextTestRunner(verbosity=1).run(suite).wasSuccessful()
    print("check: OK" if ok else "check: FAILED")
    return 0 if ok else 1


def main(argv: list[str] | None = None) -> int:
    argv = sys.argv[1:] if argv is None else argv
    if argv == ["--check"]:
        return self_test()
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("logdir", type=Path, nargs="?", help="one verify_patch run's log dir (<scratch>/logs/<sha>-<time>)")
    ap.add_argument("--expected", type=Path, help="the commit's docs/landing/expected_failures.txt")
    ap.add_argument("--validate", type=Path, metavar="FILE",
                    help="only check an expected-failures file: it parses, states the rule, its ledger ids exist")
    ap.add_argument("--root", type=Path, default=HERE.parents[1], help="--validate: the tree whose ledger it checks against")
    ap.add_argument("--require-empty", type=Path, metavar="FILE",
                    help="the deploy gate's check: exit 1 while FILE has an open entry")
    ap.add_argument("--verify-log", type=Path, help="verify_patch's own output for that run")
    ap.add_argument("--gate-log", type=Path, help="a ratchet's output for the patched tree, read instead of LOGDIR's gate step")
    ap.add_argument("--gate-baseline", type=Path, help="HEAD's blocks for --gate-log (BLOCK lines); none without it")
    ap.add_argument("--gate-results", type=Path, action="append", default=[],
                    help="a results JSON the ratchet read, for each finding's exact key (repeatable)")
    ap.add_argument("--new-as-entries", metavar="'REASON | LEDGER'",
                    help="print only the NEW failures, as expected-file entries with this reason and id")
    args = ap.parse_args(argv)
    try:
        if args.require_empty:
            code, lines = require_empty(args.require_empty)
            print("\n".join(lines), file=sys.stdout if code == 0 else sys.stderr)
            return code
        if args.validate:
            problems = file_problems(args.validate, args.root.resolve())
            print("\n".join(f"expected-failures: ERROR: {p}" for p in problems) if problems
                  else f"expected-failures: {args.validate} is valid", file=sys.stderr if problems else sys.stdout)
            return 2 if problems else 0
    except (ExpectedFileError, OSError) as e:
        print(f"expected-failures: ERROR: {e}", file=sys.stderr)
        return 2
    if args.expected is None:
        print("expected-failures: ERROR: give --expected FILE (or --validate / --require-empty)", file=sys.stderr)
        return 2
    problem = ("give a LOGDIR or --gate-log" if args.logdir is None and args.gate_log is None
               else f"no log dir {args.logdir}" if args.logdir is not None and not args.logdir.is_dir()
               else "--verify-log needs its LOGDIR" if args.verify_log and args.logdir is None else "")
    if problem:
        print(f"expected-failures: ERROR: {problem}", file=sys.stderr)
        return 2
    try:
        lines, verdict = report(args.logdir, args.expected, args.verify_log, args.gate_log, args.gate_baseline,
                                args.gate_results)
        if args.new_as_entries:
            lines = entry_lines(verdict, args.new_as_entries)
    except (ExpectedFileError, LogError, OSError) as e:
        print(f"expected-failures: ERROR: {e}", file=sys.stderr)
        return 2
    if lines:
        print("\n".join(lines))
    return 0 if verdict.ok or args.new_as_entries else 1


if __name__ == "__main__":
    sys.exit(main())
