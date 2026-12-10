"""Tests for tools/landing/expected_failures.py (run by `expected_failures.py --check`).

Synthetic cargo, vitest and verify_patch outputs cover each verdict (new, expected, fixed, not
run), the expected file's refusals (no reason, no id, a duplicate) and the log contradictions the
reader refuses. Real logs under testdata/ show that the parse matches reality (in each, the
checkout's absolute folder is written /srv/vigil/, LEAK-01; nothing else is changed):
  testdata/ee530c6-032546/cargo-test.log  lines 401-462, 1470-1601 and 2687-2700 of
      code/target-devices/verify/logs/ee530c6-032546/cargo-test.log (2026-11-15): vigil-cloud,
      the lib-less vigil-cloud-vercel, vigil-nodes with its one failing test, the last doc tests
      and cargo's list of failed targets
  testdata/16c45da8-084459/cargo-test.log  lines 1945-1979 of
      code/target-landing/verify-b34/logs/16c45da8-084459/cargo-test.log (2026-11-18): vigil-mujoco's
      lib, then its tests/engine.rs, whose line 1959 (here 15) is MuJoCo's warning spliced into a test
      line ("WARNINGtest dof_damping_write_sets_the_decay ... : flex 'cloth' ..."), its "ok" two lines on
      (gap #181: the scorer counted 17 of the 18 and refused the run)
  testdata/cce24f7-222702/web-test.log    all of code/target-claims/verify/logs/cce24f7-222702/
      web-test.log (2026-11-14): three failing tests in two files
  testdata/fire-doors-273779f2/ratchet.log and integrity.json  FIRE-DOORS' ratchet on 273779f2 plus
      its patch (code/target-carehome/r2-firedoors/code/target-fd/ratchet2.log and integrity2.json,
      2026-11-15, check.py run then ratchet against docs/audit/2026-11-12/open.json): 37 known and
      the 15 hardware/manifest.json blocks the phase-B commits carry from DOCK on
"""
from __future__ import annotations

import contextlib
import datetime
import io
import json
import os
import re
import shutil
import sys
import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import expected_failures as ef  # noqa: E402

ROOT = HERE.parents[1]
DATA = HERE / "testdata"


# ---- synthetic logs ---------------------------------------------------------------------

def running(src: str, stem: str, unittests: bool = True) -> str:
    return f"     Running {'unittests ' if unittests else ''}{src} (/s/build/release/deps/{stem}-0123456789abcdef)"


def binary(header: str, tests: list[tuple[str, str]], rerun: str | None = None, crash: bool = False) -> list[str]:
    """One test binary's libtest output: `tests` are (name, ok|FAILED|ignored)."""
    out = [header, "", f"running {len(tests)} tests"] + [f"test {n} ... {s}" for n, s in tests]
    if crash:
        return out + [f"error: test failed, to rerun pass `{rerun}`", "", "Caused by:",
                      "  process didn't exit successfully: `/s/x` (signal: 11, SIGSEGV: invalid memory reference)"]
    failed = [n.split(" - ")[0] for n, s in tests if s == "FAILED"]
    if failed:
        out += ["", "failures:", ""]
        for n in failed:
            # Captured output that looks like libtest's own lines must not count.
            out += [f"---- {n} stdout ----", "test captured::looks_like_a_result ... ok", "error: printed by the test",
                    f"thread '{n}' (1) panicked at src/lib.rs:1:1:", "boom", ""]
        out += ["", "failures:"] + [f"    {n}" for n in failed]
    p = sum(s == "ok" for _, s in tests)
    i = sum(s.startswith("ignored") for _, s in tests)
    out += ["", f"test result: {'FAILED' if failed else 'ok'}. {p} passed; {len(failed)} failed; {i} ignored; "
                f"0 measured; 0 filtered out; finished in 0.01s", ""]
    if failed:
        out.append(f"error: test failed, to rerun pass `{rerun}`")
    return out


def doc(crate: str) -> list[str]:
    return [f"   Doc-tests {crate}", "", "running 0 tests", "",
            "test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s", ""]


def closing(*targets: str) -> list[str]:
    if not targets:
        return []
    return [f"error: {len(targets)} target{'s' if len(targets) > 1 else ''} failed:"] + [f"    `{t}`" for t in targets]


def cargo_log(fail_place: bool = True) -> str:
    """vigil-a: a lib with a failing test, a bin, a test file; vigil-b: a lib-less package (its bin
    follows vigil-a's tests); vigil-c: a lib with an ignored test."""
    lines = ["   Compiling vigil-a v0.1.0 (/s/tree/code/crates/vigil-a)", "    Finished `release` profile"]
    lines += binary(running("src/lib.rs", "vigil_a"),
                    [("place::tests::bounds_hold", "FAILED" if fail_place else "ok"), ("place::tests::plain", "ok"),
                     ("place::tests::panics - should panic", "ok")], rerun="-p vigil-a --lib")
    lines.insert(len(lines) - 6, "test place::tests::slow has been running for over 60 seconds")
    lines += binary(running("src/bin/a-tool.rs", "a_tool"), [])
    lines += binary(running("tests/routine.rs", "routine", unittests=False), [("n_05", "ok"), ("n_06", "ok")])
    lines += binary(running("api/index.rs", "index"), [("tests::serves", "ok")])
    lines += binary(running("src/lib.rs", "vigil_c"), [("gpu::tests::needs_a_gpu", "ignored, needs the GPU"),
                                                        ("cpu::tests::adds", "ok")])
    lines += doc("vigil_a") + doc("vigil_c")
    lines += closing("-p vigil-a --lib") if fail_place else []
    return "\n".join(lines) + "\n"


ENGINE = "cargo:vigil_m/tests/engine.rs::"
WARN = "WARNING: flex 'cloth' is not rigid and has no equality constraints or passive forces"
"""MuJoCo's warning; in verify-b34's cargo-test.log libtest's `test <name> ... ` landed inside it."""


def split_log(*splits: tuple[str, ...], lib: list[tuple[str, str]] = ()) -> str:
    """vigil-m: a lib (`lib`'s tests), then tests/engine.rs (five tests, c_after failing), with each
    split's first line, one of libtest's, replaced by the rest: the same line as another output split it."""
    lines = binary(running("src/lib.rs", "vigil_m"), list(lib)) + binary(
        running("tests/engine.rs", "engine", unittests=False),
        [("a_prefix", "ok"), ("b_split", "ok"), ("c_after", "FAILED"), ("d_ignored", "ignored"), ("e_plain", "ok")],
        rerun="-p vigil-m --test engine")
    for line, *instead in splits:
        at = lines.index(line)
        lines[at:at + 1] = instead
    return "\n".join(lines + doc("vigil_m") + closing("-p vigil-m --test engine")) + "\n"


def vitest_log(failing: list[str], suites: list[str] = (), passed: int = 40, files: int = 10, errors: int = 0,
               finished: bool = True) -> str:
    lines = [" RUN  v5.1.0 /s/tree/web", ""]
    for t in failing:
        lines += [f" ❯ {t.split(' > ')[0]} (3 tests | 1 failed) 20ms", f"     × {t.split(' > ')[-1]} 12ms"]
    if suites:
        lines += ["", f"⎯⎯⎯⎯⎯⎯ Failed Suites {len(suites)} ⎯⎯⎯⎯⎯⎯", ""]
        for s in suites:
            lines += [f" FAIL  {s} [ {s} ]", "Error: Cannot find module 'x'", "⎯⎯⎯⎯[1/1]⎯", ""]
    if failing:
        lines += ["", f"⎯⎯⎯⎯⎯⎯⎯ Failed Tests {len(failing)} ⎯⎯⎯⎯⎯⎯⎯", ""]
        for t in failing:
            lines += [f" FAIL  {t}", "AssertionError: expected 1 to be 2", " ❯ src/x.test.ts:3:5", "⎯⎯⎯⎯[1/1]⎯", ""]
    if errors:
        lines += ["⎯⎯⎯⎯⎯⎯ Unhandled Errors ⎯⎯⎯⎯⎯⎯", "Error: late rejection", ""]
    if not finished:
        return "\n".join(lines) + "\n"
    nf = len({t.split(" > ")[0] for t in failing} | set(suites))
    tf = f"{nf} failed | {files - nf} passed ({files})" if nf else f"{files} passed ({files})"
    tt = f"{len(failing)} failed | {passed} passed ({passed + len(failing)})" if failing else f"{passed} passed ({passed})"
    lines += ["", f" Test Files  {tf}", f"      Tests  {tt}"]
    if errors:
        lines.append(f"     Errors  {errors} error{'s' if errors > 1 else ''}")
    lines += ["   Start at  02:09:23", "   Duration  7.70s", ""]
    return "\n".join(lines) + "\n"


def verify_log(logdir: Path, steps: dict[str, str], end: str | None = "auto") -> str:
    lines = [f"verify_patch: HEAD {logdir.name.split('-')[0]} + /s/p.patch"]
    for name, status in steps.items():
        lines.append(f"  ok    {name}" if status == "ok" else f"  FAIL  {name} (log: {logdir}/{name}.log)")
    if end == "auto":
        end = "PASS" if all(s == "ok" for s in steps.values()) else "FAIL"
    if end:
        lines.append(f"verify_patch: {end}")
    return "\n".join(lines) + "\n"


A_FAIL = "cargo:vigil_a/src/lib.rs::place::tests::bounds_hold"


def ef_utime(path: Path, when: float) -> None:
    os.utime(path, (when, when))


def entry(tid: str, reason: str = "reads a stale bounds file until phase C", ledger: str = "N-05") -> str:
    return f"{tid} | {reason} | {ledger}\n"


NO_BLOCKS = "HEAD already blocks on 0 line(s); this patch adds 0\n"
# The log dir is abc1234-101010: verify_patch made it at 10:10:10 (local time), after HEAD's baseline run.
T0 = datetime.datetime(2027, 1, 15, 10, 10, 10).timestamp() + 30


class Run:
    """A verify_patch scratch in a temporary directory (<scratch>/logs/<sha>-<time>/ and, with
    gate(), the gate's baseline and runs), and the tool's verdict on it."""

    def __init__(self, case: unittest.TestCase, cargo: str | None = None, vitest: str | None = None,
                 expected: str = "", verify: dict[str, str] | None = None, verify_end: str | None = "auto",
                 gate_log: str | None = None):
        tmp = tempfile.TemporaryDirectory()
        case.addCleanup(tmp.cleanup)
        self.scratch = Path(tmp.name) / "verify"
        self.logdir = self.scratch / "logs" / "abc1234-101010"
        self.logdir.mkdir(parents=True)
        if cargo is not None:
            (self.logdir / "cargo-test.log").write_text(cargo)
        if vitest is not None:
            (self.logdir / "web-test.log").write_text(vitest)
        if gate_log is not None:
            (self.logdir / "gate-integrity.log").write_text(gate_log)
        self.expected = Path(tmp.name) / "expected_failures.txt"
        self.expected.write_text("# header\n" + expected)
        self.verify = None
        if verify is not None:
            self.verify = Path(tmp.name) / "verify.log"
            self.verify.write_text(verify_log(self.logdir, verify, verify_end))

    def gate(self, added: list[str], baseline: list[str] | None = None, full: list[str] | None = None,
             results: str | None = None, found: bool = True, on_head: int | None = None,
             earlier_step: bool = True) -> "Run":
        """The gate step as verify_patch leaves it: gate-integrity.log (the lines this patch adds),
        HEAD's baseline file, HEAD's baseline run and the patched tree's run (its ratchet.log and,
        with `results`, the findings it read), with the mtimes that order them."""
        heads = len(baseline or []) if on_head is None else on_head
        log = self.logdir / "gate-integrity.log"
        log.write_text(f"HEAD already blocks on {heads} line(s); this patch adds {len(added)}\n"
                       + "".join(f"{line}\n" for line in added))
        if earlier_step:
            (self.logdir / "browser-gl.log").write_text("")
        for p in self.logdir.glob("*.log"):
            ef_utime(p, T0)
        ef_utime(log, T0 + 20)
        if baseline is not None:
            (self.scratch / "gate-baseline").mkdir()
            (self.scratch / "gate-baseline" / "abc1234ffffffffffffffffffffffffffffffffff.txt").write_text(
                "".join(f"{line}\n" for line in sorted(baseline)))
        runs = self.scratch / "gate" / "runs"
        for n, lines, when in [(1, baseline or [], T0 - 50), (2, full, T0 + 10 if found else T0 + 30)]:
            if lines is None:
                continue
            d = runs / f"abc1234+tree-{n}"
            d.mkdir(parents=True)
            (d / "ratchet.log").write_text("".join(f"{line}\n" for line in lines) + "ratchet: 1 known\n")
            if results is not None and n == 2:
                (d / "integrity.json").write_text(results)
                (d / "results.list").write_text(f"/elsewhere/runs/abc1234+tree-2/integrity.json\n")
            (d / "summary.txt").write_text("ran   integrity\n")
            ef_utime(d / "summary.txt", when)
        return self

    def verdict(self) -> ef.Verdict:
        return ef.report(self.logdir, self.expected, self.verify)[1]

    def main(self) -> tuple[int, str, str]:
        out, err = io.StringIO(), io.StringIO()
        argv = [str(self.logdir), "--expected", str(self.expected)]
        if self.verify:
            argv += ["--verify-log", str(self.verify)]
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = ef.main(argv)
        return code, out.getvalue(), err.getvalue()


# ---- the tests --------------------------------------------------------------------------

class TestIds(unittest.TestCase):
    def test_valid_ids(self):
        for tid in [A_FAIL, "cargo:vigil_a/tests/routine.rs::n_05", "cargo:vigil_a/src/lib.rs",
                    "cargo:vigil_a/doc::src/lib.rs - place (line 3)", "cargo-build:vigil-a (lib test)",
                    "vitest:src/x.test.ts > walker > stays | inside", "vitest:src/x.test.ts",
                    "vitest-run:unhandled errors", "step:gate-integrity",
                    "gate:NEW provenance: hardware/manifest.json:code/crates/vigil-hw/src/asm.rs",
                    "gate:DUP-02 clones: a.rs ~ b.rs", "gate:CONFIG open.json: no such id",
                    # FIRE-DOORS' known classes are one test each, e.g.:
                    "cargo:vigil_wing/src/lib.rs::routine::tests::n_05_walker_user_paths_are_planned_for_the_pelvis_only",
                    "cargo:vigil_scene/tests/scene.rs::every_part_names_a_material_with_its_values",
                    "cargo:vigil_scene/tests/scene.rs::the_shell_has_every_room_wall_and_window_and_its_floor_area",
                    "cargo:vigil_world/src/lib.rs::place_bounds::tests::"
                    "the_place_bounds_table_matches_the_model_and_the_aid_places"]:
            self.assertIsNone(ef.id_error(tid), tid)

    def test_invalid_ids(self):
        for tid in ["vigil_a::place::bounds", "cargo:vigil_a", "cargo:vigil_a/::x", "cargo:vigil_a/src/lib.rs::",
                    "cargo:/src/lib.rs::x", "vitest:", "vitest: > x", "step:", " cargo:vigil_a/src/lib.rs::x",
                    "gate:hardware/manifest.json", "gate:NEW provenance:", "gate:"]:
            self.assertIsNotNone(ef.id_error(tid), tid)


class TestExpectedFile(unittest.TestCase):
    def test_the_repository_file_parses_states_the_rule_and_its_entries_are_valid(self):
        # Phase B adds entries; only the deploy gate's landing-empty step requires the file empty.
        path = ROOT / "docs/landing/expected_failures.txt"
        self.assertEqual(ef.file_problems(path, ROOT), [])
        text = path.read_text()
        self.assertIn("each phase-B commit updates this file; phase C's data step deletes", text.replace("\n# ", " "))
        self.assertIn("it ends empty", text)

    def test_entries_comments_and_a_title_with_a_bar(self):
        got = ef.read_expected("# c\n\n" + entry(A_FAIL) + entry("vitest:src/x.test.ts > a | b", "why", "N-05,#139"))
        self.assertEqual([(e.test_id, e.reason, e.ledger, e.line) for e in got],
                         [(A_FAIL, "reads a stale bounds file until phase C", "N-05", 3),
                          ("vitest:src/x.test.ts > a | b", "why", "N-05, #139", 4)])

    def test_plan_ids_alone_and_mixed(self):
        # The regen-2 ruling: GEN-HW is the plan's staleness window under D1, not a defect.
        gen_hw = "gate:NEW provenance: hardware/manifest.json:code/crates/vigil-hw/src/asm.rs"
        got = ef.read_expected(entry(gen_hw, "excluded in phase B (D1); from B2", "plan:regen2-D1")
                               + entry(A_FAIL, "why", "N-05,  plan:regen2-D1") + entry("vitest:a.test.ts", "w", "#139"))
        self.assertEqual([e.ledger for e in got], ["plan:regen2-D1", "N-05, plan:regen2-D1", "#139"])
        for good in ["plan:regen2", "plan:regen2-D1", "plan:a1-b2-c3"]:
            self.assertTrue(ef.LEDGER.match(good), good)

    def test_malformed_plan_ids_are_refused_with_exit_2(self):
        for bad in ["plan:", "plan:Bad Id", "plan:Bad", "plan:-x", "plan:x--y", "plan:x-", "plan:regen 2", "PLAN:x",
                    "plan:x_y"]:
            with self.assertRaises(ef.ExpectedFileError, msg=bad) as cm:
                ef.read_expected(entry(A_FAIL, "why", bad))
            self.assertIn("plan:regen2-D1", str(cm.exception))
            code, out, err = Run(self, cargo=cargo_log(), expected=entry(A_FAIL, "why", f"N-05, {bad}")).main()
            self.assertEqual((code, out), (2, ""), bad)
            self.assertIn("is not a ledger id (N-05), a task (#139) or a plan", err)

    def test_malformed_entries_are_refused(self):
        for text, why in [(f"{A_FAIL} | N-05\n", "needs"), (f"{A_FAIL} |  | N-05\n", "no reason"),
                          (f"{A_FAIL} | why |\n", "no ledger"), (f"{A_FAIL} | why | soon\n", "not a ledger"),
                          ("| why | N-05\n", "no test id"), ("place::tests::bounds_hold | why | N-05\n", "starts with"),
                          (A_FAIL + "\n", "needs")]:
            with self.assertRaises(ef.ExpectedFileError, msg=text) as cm:
                ef.read_expected(text)
            self.assertIn(why, str(cm.exception))

    def test_a_duplicate_is_refused(self):
        with self.assertRaises(ef.ExpectedFileError) as cm:
            ef.read_expected(entry(A_FAIL) + entry(A_FAIL, "again", "#139"))
        self.assertIn("duplicate of line 1", str(cm.exception))

    def test_main_refuses_a_malformed_file_with_exit_2_and_no_summary(self):
        code, out, err = Run(self, cargo=cargo_log(), expected=entry(A_FAIL) + entry(A_FAIL)).main()
        self.assertEqual(code, 2)
        self.assertNotIn("expected-failures: 0 new", out)
        self.assertIn("duplicate", err)


D07 = "gate:D-07 provenance: qnx/manifest.json:code/crates/vigil-nodes/src/bin/{} | the QNX evidence predates N-21 | D-07, #158\n"


class TestFileChecks(unittest.TestCase):
    """The always-run check (valid entries are allowed) and the deploy gate's landing-empty step."""

    def tree(self, entries: str, header: str | None = None) -> tuple[Path, Path]:
        """A tree with a ledger (D-07, N-05), its open.json, and an expected file: the repository's
        own header (or `header`) and `entries`."""
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name)
        audit = root / "docs/audit/2026-11-12"
        audit.mkdir(parents=True)
        (audit / "LEDGER.md").write_text("| id | finding |\n|---|---|\n| D-07 | QNX evidence | \n| N-05 | the ratchet |\n")
        (audit / "open.json").write_text(json.dumps({"ledger": "docs/audit/2026-11-12/LEDGER.md", "open": {}}))
        path = root / "docs/landing/expected_failures.txt"
        path.parent.mkdir(parents=True)
        if header is None:
            header = "".join(line + "\n" for line in (ROOT / "docs/landing/expected_failures.txt").read_text().splitlines()
                             if line.startswith("#"))
        path.write_text(header + entries)
        return root, path

    VALID = (D07.format("care-node.rs") + D07.format("gateway.rs")
             + entry("cargo:vigil_wing/src/lib.rs::routine::tests::n_05_walker_user_paths_are_planned_for_the_pelvis_only",
                     "the ratchet waits for the regenerated routine", "N-05")
             + entry("gate:NEW provenance: hardware/manifest.json:code/crates/vigil-hw/src/asm.rs",
                     "excluded in phase B (D1); from B2", "plan:regen2-D1")
             + entry("vitest:src/a.test.ts > a > b", "reads the stale recording", "#139"))

    def cli(self, *argv: str) -> tuple[int, str, str]:
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = ef.main(list(argv))
        return code, out.getvalue(), err.getvalue()

    def test_valid_entries_pass_the_always_run_check(self):
        root, path = self.tree(self.VALID)
        self.assertEqual(ef.file_problems(path, root), [])
        self.assertEqual(self.cli("--validate", str(path), "--root", str(root))[0], 0)

    def test_the_same_entries_fail_the_deploy_gates_landing_empty(self):
        root, path = self.tree(self.VALID)
        code, out, err = self.cli("--require-empty", str(path))
        self.assertEqual((code, out), (1, ""))
        self.assertIn(f"5 entries open in {path}: no deploy while any is open", err)
        self.assertIn("phase C's data step deletes the entries, and the file ends empty", err)
        self.assertEqual(err.count("\n  open  "), 5)

    def test_the_empty_file_passes_both(self):
        root, path = self.tree("")
        self.assertEqual(ef.file_problems(path, root), [])
        self.assertEqual(self.cli("--validate", str(path), "--root", str(root))[0], 0)
        code, out, _ = self.cli("--require-empty", str(path))
        self.assertEqual(code, 0)
        self.assertIn("has no open entry: deploy allowed", out)

    def test_an_unknown_ledger_id_fails(self):
        root, path = self.tree(self.VALID + entry("step:web-lint", "a lint rule", "Z-99"))
        problems = ef.file_problems(path, root)
        self.assertEqual(len(problems), 1)
        self.assertIn("step:web-lint: Z-99 is not an id of docs/audit/2026-11-12/LEDGER.md", problems[0])
        code, _, err = self.cli("--validate", str(path), "--root", str(root))
        self.assertEqual(code, 2)
        self.assertIn("Z-99", err)

    def test_a_header_without_the_rule_or_a_malformed_entry_fails(self):
        root, path = self.tree(self.VALID, header="# Expected failures.\n")
        self.assertEqual(len(ef.file_problems(path, root)), 2)
        root, path = self.tree(entry(A_FAIL, "why", "plan:Bad Id"))
        self.assertIn("plan:Bad Id", ef.file_problems(path, root)[0])
        self.assertEqual(self.cli("--require-empty", str(path))[0], 2)

    def test_the_repository_ledger_is_read_as_the_ratchet_reads_it(self):
        known, ledger = ef.ledger_ids(ROOT)
        self.assertEqual(ledger, ROOT / "docs/audit/2026-11-12/LEDGER.md")
        self.assertIn("D-07", known)
        self.assertNotIn("Z-99", known)


class TestCargo(unittest.TestCase):
    def test_a_failure_not_expected_is_new(self):
        code, out, _ = Run(self, cargo=cargo_log()).main()
        self.assertEqual(code, 1)
        self.assertIn(f"NEW       {A_FAIL}  (FAILED)", out)
        self.assertEqual(out.splitlines()[-1], "expected-failures: 1 new, 0 expected still failing, 0 fixed, 0 not run")

    def test_an_expected_failure_still_failing(self):
        code, out, _ = Run(self, cargo=cargo_log(), expected=entry(A_FAIL)).main()
        self.assertEqual(code, 0)
        self.assertIn(f"EXPECTED  {A_FAIL} | reads a stale bounds file until phase C | N-05", out)
        self.assertEqual(out.splitlines()[-1], "expected-failures: 0 new, 1 expected still failing, 0 fixed, 0 not run")

    def test_an_expected_failure_that_passes_is_fixed(self):
        code, out, _ = Run(self, cargo=cargo_log(fail_place=False), expected=entry(A_FAIL)).main()
        self.assertEqual(code, 0)
        self.assertIn("FIXED     " + A_FAIL, out)
        self.assertIn("delete the entry", out)
        self.assertEqual(out.splitlines()[-1], "expected-failures: 0 new, 0 expected still failing, 1 fixed, 0 not run")

    def test_tests_that_did_not_run_are_never_fixed(self):
        absent = {"cargo:vigil_z/src/lib.rs::x": "its test binary did not run",
                  "cargo:vigil_c/src/lib.rs::gpu::tests::needs_a_gpu": "ignored",
                  "cargo:vigil_a/tests/routine.rs::n_07": "ran without it",
                  "vitest:src/x.test.ts > a > b": "no web-test log",
                  "step:web-lint": "no --verify-log"}
        v = Run(self, cargo=cargo_log(), expected=entry(A_FAIL) + "".join(entry(t) for t in absent)).verdict()
        self.assertEqual(v.summary(), "expected-failures: 0 new, 1 expected still failing, 0 fixed, 5 not run")
        for e, why in v.not_run:
            self.assertIn(absent[e.test_id], why)

    def test_no_cargo_log_leaves_every_cargo_entry_not_run(self):
        v = Run(self, vitest=vitest_log([]), expected=entry(A_FAIL)).verdict()
        self.assertEqual(v.summary(), "expected-failures: 0 new, 0 expected still failing, 0 fixed, 1 not run")
        self.assertIn("no cargo-test log", v.not_run[0][1])

    def test_ids_name_the_crate_the_target_and_the_test(self):
        run = ef.read_cargo(cargo_log())
        self.assertEqual(list(run.failing), [A_FAIL])
        self.assertIn("cargo:vigil_a/src/lib.rs::place::tests::panics", run.passing)   # " - should panic" dropped
        self.assertIn("cargo:vigil_a/tests/routine.rs::n_05", run.passing)
        # vigil-b has no lib: its bin starts a group of its own, named after that bin.
        self.assertIn("cargo:index/api/index.rs::tests::serves", run.passing)
        self.assertNotIn("cargo:vigil_a/api/index.rs::tests::serves", run.passing)
        self.assertIn("cargo:vigil_c/src/lib.rs::gpu::tests::needs_a_gpu", run.ignored)
        self.assertNotIn("cargo:vigil_a/src/lib.rs::captured::looks_like_a_result", run.passing)
        self.assertTrue(run.complete)

    def test_a_crashed_binary_is_new_and_its_unreported_tests_did_not_run(self):
        lines = binary(running("src/lib.rs", "vigil_a"), [("place::tests::plain", "ok")], rerun="-p vigil-a --lib",
                       crash=True) + doc("vigil_a") + closing("-p vigil-a --lib")
        v = Run(self, cargo="\n".join(lines), expected=entry(A_FAIL)).verdict()
        self.assertEqual([t for t, _ in v.new], ["cargo:vigil_a/src/lib.rs"])
        self.assertIn("stopped before naming it", v.not_run[0][1])

    def test_a_binary_that_aborts_after_a_listed_failure_is_new(self):
        # A test FAILED, then the process aborted: no test result. The binary is NEW even with that test listed.
        lines = binary(running("src/lib.rs", "vigil_a"), [("place::tests::bounds_hold", "FAILED"), ("place::tests::plain", "ok")],
                       rerun="-p vigil-a --lib", crash=True) + doc("vigil_a") + closing("-p vigil-a --lib")
        log = "\n".join(lines).replace("signal: 11, SIGSEGV: invalid memory reference", "signal: 6, SIGABRT: process abort signal")
        self.assertIn("test place::tests::bounds_hold ... FAILED\n", log)
        self.assertNotIn("test result: FAILED", log)
        code, out, err = Run(self, cargo=log, expected=entry(A_FAIL)).main()
        self.assertEqual((code, err), (1, ""))
        self.assertIn("NEW       cargo:vigil_a/src/lib.rs  (the binary stopped before its test result (cargo: rerun with "
                      "-p vigil-a --lib))", out)
        self.assertIn(f"EXPECTED  {A_FAIL} | ", out)
        self.assertEqual(out.splitlines()[-1], "expected-failures: 1 new, 1 expected still failing, 0 fixed, 0 not run")
        # Its failing test is scored as before; only an entry for the binary's own id covers the binary.
        v = Run(self, cargo=log).verdict()
        self.assertEqual([t for t, _ in v.new], [A_FAIL, "cargo:vigil_a/src/lib.rs"])
        v = Run(self, cargo=log, expected=entry(A_FAIL) + entry("cargo:vigil_a/src/lib.rs")).verdict()
        self.assertEqual(v.summary(), "expected-failures: 0 new, 2 expected still failing, 0 fixed, 0 not run")

    def test_a_test_result_line_split_by_other_output_leaves_its_binary_new(self):
        # Not recognised, so the binary has no test result: NEW, with or without a failing test named.
        text = (DATA / "16c45da8-084459/cargo-test.log").read_text()
        run = ef.read_cargo(text.replace("\ntest result: ok. 18 passed", "\nWARNINGtest result: ok. 18 passed"))
        self.assertEqual(run.failing["cargo:vigil_mujoco/tests/engine.rs"], "the binary stopped before its test result")
        log = split_log().replace("\ntest result: FAILED.", "\nWARNINGtest result: FAILED.")
        code, out, _ = Run(self, cargo=log, expected=entry(ENGINE + "c_after")).main()
        self.assertEqual(code, 1)
        self.assertIn("NEW       cargo:vigil_m/tests/engine.rs  (the binary stopped before its test result (cargo: rerun "
                      "with -p vigil-m --test engine))", out)
        self.assertEqual(out.splitlines()[-1], "expected-failures: 1 new, 1 expected still failing, 0 fixed, 0 not run")

    def test_a_build_failure_is_new_and_no_cargo_test_ran(self):
        log = ("error[E0063]: missing field `lying_side`\nerror: aborting due to 1 previous error\n"
               "error: could not compile `vigil-wing` (test \"aid_fetch\") due to 1 previous error\n"
               "warning: build failed, waiting for other jobs to finish...\n")
        v = Run(self, cargo=log, expected=entry(A_FAIL)).verdict()
        self.assertEqual([t for t, _ in v.new], ['cargo-build:vigil-wing (test "aid_fetch")'])
        self.assertIn("did not compile", v.not_run[0][1])

    def test_a_run_that_stopped_early_is_new(self):
        log = cargo_log().split("   Doc-tests")[0]
        new = [t for t, _ in Run(self, cargo=log, expected=entry(A_FAIL)).verdict().new]
        self.assertEqual(new, ["cargo-run:no list of failed targets"])
        cut = "\n".join(binary(running("src/lib.rs", "vigil_a"), [("place::tests::plain", "ok")])[:4])
        new = [t for t, _ in Run(self, cargo=cut).verdict().new]
        self.assertEqual(new, ["cargo:vigil_a/src/lib.rs", "cargo-run:no doc tests"])

    def test_an_unknown_cargo_error_is_new(self):
        new = Run(self, cargo="error: failed to load manifest for workspace member `/s/x`\n").verdict().new
        self.assertEqual([t for t, _ in new], ["cargo-run:failed to load manifest for workspace member `/s/x`",
                                               "cargo-run:no test binary ran"])

    def test_counts_that_disagree_with_the_test_result_are_refused(self):
        log = cargo_log().replace("2 passed; 1 failed", "3 passed; 1 failed", 1)
        with self.assertRaisesRegex(ef.LogError, "its test result says 3, 1, 0"):
            ef.read_cargo(log)

    def test_test_lines_split_by_other_output_are_attributed(self):
        # A native library's stdout lands before a name, between a name and its verdict, or both (#181).
        log = split_log(("test a_prefix ... ok", "WARNINGtest a_prefix ... ok"),
                        ("test b_split ... ok", "WARNINGtest b_split ... " + WARN[len("WARNING"):],
                         "Element name 'cloth', id 0", "ok", ""),
                        ("test c_after ... FAILED", "test c_after ... " + WARN, "Element name 'cloth', id 0", "FAILED"),
                        ("test d_ignored ... ignored", "noisetest d_ignored ... ", "ignored"))
        run = ef.read_cargo(log)
        self.assertEqual(run.failing, {ENGINE + "c_after": "FAILED"})
        self.assertLessEqual({ENGINE + "a_prefix", ENGINE + "b_split", ENGINE + "e_plain"}, run.passing)
        self.assertEqual(run.ignored, {ENGINE + "d_ignored"})
        self.assertTrue(run.complete)
        self.assertIn("; 4 test lines split by other output (lines ", run.note)
        r = Run(self, cargo=log, expected=entry(ENGINE + "c_after") + entry(ENGINE + "b_split"))
        code, out, err = r.main()
        self.assertEqual((code, err), (0, ""))
        self.assertIn(f"FIXED     {ENGINE}b_split", out)
        self.assertEqual(out.splitlines()[-1], "expected-failures: 0 new, 1 expected still failing, 1 fixed, 0 not run")

    def test_a_test_line_without_a_verdict_is_refused(self):
        # Before the next test: a plain name line, and a split one whose verdict is glued to other output.
        for split in [("test b_split ... ok", "test b_split ... "),
                      ("test b_split ... ok", "WARNINGtest b_split ... : flex 'cloth'", "Element name 'cloth', id 0ok")]:
            with self.assertRaisesRegex(ef.LogError, r"test b_split has no verdict \(ok, FAILED or ignored\) before "
                                                     r"the next test on line \d+: the log does not account for it"):
                ef.read_cargo(split_log(split))
        # Before the failures list, and before the test result even where its counts leave the test out.
        with self.assertRaisesRegex(ef.LogError, "test e_plain has no verdict .* before the failures list"):
            ef.read_cargo(split_log(("test e_plain ... ok", "WARNINGtest e_plain ... " + WARN[len("WARNING"):])))
        log = split_log(("test x ... ok", "WARNINGtest x ... : flex 'cloth'", "Element name 'cloth', id 0"),
                        lib=[("x", "ok")]).replace("ok. 1 passed;", "ok. 0 passed;", 1)
        with self.assertRaisesRegex(ef.LogError, r"^line 4: cargo:vigil_m/src/lib.rs: test x has no verdict .* before "
                                                 r"its test result on line 7"):
            ef.read_cargo(log)
        code, out, err = Run(self, cargo=log, expected=entry(ENGINE + "c_after")).main()
        self.assertEqual((code, out), (2, ""))
        self.assertIn("expected-failures: ERROR: line 4: cargo:vigil_m/src/lib.rs: test x has no verdict", err)

    def test_a_split_line_that_could_name_two_tests_is_refused(self):
        log = split_log(("test a_prefix ... ok", "WARNING: test model xtest a_prefix ... ok"))
        with self.assertRaisesRegex(ef.LogError, r"could name 2 tests \(model xtest a_prefix / a_prefix\)"):
            ef.read_cargo(log)

    def test_a_rerun_hint_that_contradicts_the_grouping_is_refused(self):
        log = cargo_log().replace("`-p vigil-a --lib`", "`-p vigil-z --lib`")
        with self.assertRaisesRegex(ef.LogError, "belongs to package vigil-z"):
            ef.read_cargo(log)

    def test_the_closing_list_must_match_the_failing_binaries(self):
        log = cargo_log().replace("error: 1 target failed:\n    `-p vigil-a --lib`",
                                  "error: 2 targets failed:\n    `-p vigil-a --lib`\n    `-p vigil-c --lib`")
        with self.assertRaisesRegex(ef.LogError, "cargo lists 2 failed target"):
            ef.read_cargo(log)

    def test_a_second_package_with_the_same_source_starts_a_group(self):
        lines = binary(running("src/lib.rs", "vigil_a"), []) + binary(running("src/main.rs", "a"), [("t", "ok")]) \
            + binary(running("src/main.rs", "b"), [("t", "ok")]) + doc("vigil_a")
        run = ef.read_cargo("\n".join(lines))
        self.assertEqual(run.passing >= {"cargo:vigil_a/src/main.rs::t", "cargo:b/src/main.rs::t"}, True)


class TestVitest(unittest.TestCase):
    T1 = "src/scene/walker.test.ts > walker > stays inside the place bounds"
    T2 = "src/data/route.test.ts > route > reaches the bathroom"

    def test_new_expected_and_not_shown_passing(self):
        log = vitest_log([self.T1, self.T2])
        r = Run(self, vitest=log, expected=entry("vitest:" + self.T1) + entry("vitest:src/a.test.ts > a > b"))
        code, out, _ = r.main()
        self.assertEqual(code, 1)
        self.assertIn(f"NEW       vitest:{self.T2}  (FAIL)", out)
        self.assertIn(f"EXPECTED  vitest:{self.T1}", out)
        # vitest names failing tests only: a test that is not failing never counts as fixed.
        self.assertIn("NOT RUN   vitest:src/a.test.ts > a > b", out)
        self.assertIn("cannot show it passed", out)
        self.assertEqual(out.splitlines()[-1], "expected-failures: 1 new, 1 expected still failing, 0 fixed, 1 not run")

    def test_a_file_that_did_not_load(self):
        v = Run(self, vitest=vitest_log([], suites=["src/app/paths.test.ts"]),
                expected=entry("vitest:src/app/paths.test.ts > paths > x")).verdict()
        self.assertEqual([t for t, _ in v.new], ["vitest:src/app/paths.test.ts"])
        self.assertIn("failed outside its tests", v.not_run[0][1])

    def test_unhandled_errors_and_an_unfinished_run_are_new(self):
        v = Run(self, vitest=vitest_log([], errors=1)).verdict()
        self.assertEqual([t for t, _ in v.new], ["vitest-run:unhandled errors"])
        v = Run(self, vitest=vitest_log([self.T1], finished=False), expected=entry("vitest:src/a.test.ts > a")).verdict()
        self.assertEqual([t for t, _ in v.new], ["vitest-run:no summary", "vitest:" + self.T1])
        self.assertIn("did not finish", v.not_run[0][1])

    def test_an_expected_run_error_that_is_gone_is_fixed(self):
        v = Run(self, vitest=vitest_log([]), expected=entry("vitest-run:unhandled errors")).verdict()
        self.assertEqual(v.summary(), "expected-failures: 0 new, 0 expected still failing, 1 fixed, 0 not run")

    def test_counts_that_disagree_with_the_summary_are_refused(self):
        log = vitest_log([self.T1]).replace("Tests  1 failed", "Tests  2 failed")
        with self.assertRaisesRegex(ef.LogError, "vitest counts 2"):
            ef.read_vitest(log)


class TestVerifyLog(unittest.TestCase):
    def test_a_failing_step_without_a_failing_test_is_new(self):
        r = Run(self, cargo=cargo_log(), expected=entry(A_FAIL),
                verify={"cargo-check": "ok", "cargo-test": "FAIL", "ts-sync": "ok", "web-lint": "FAIL",
                        "gate-integrity": "ok"}, gate_log=NO_BLOCKS)
        code, out, _ = r.main()
        self.assertEqual(code, 1)
        self.assertIn("NEW       step:web-lint", out)
        self.assertNotIn("step:cargo-test", out)       # its log names the failing test
        self.assertNotIn("note: no --verify-log", out)

    def test_a_test_step_that_failed_with_no_failing_test_is_new(self):
        v = Run(self, cargo=cargo_log(fail_place=False), verify={"cargo-test": "FAIL"}).verdict()
        self.assertEqual([t for t, _ in v.new], ["step:cargo-test"])

    def test_an_expected_step_that_passes_is_fixed(self):
        v = Run(self, cargo=cargo_log(), expected=entry(A_FAIL) + entry("step:gate-integrity"),
                verify={"cargo-test": "FAIL", "gate-integrity": "ok"}, gate_log=NO_BLOCKS).verdict()
        self.assertEqual(v.summary(), "expected-failures: 0 new, 1 expected still failing, 1 fixed, 0 not run")

    def test_an_unfinished_verify_is_new(self):
        v = Run(self, cargo=cargo_log(fail_place=False), verify={"cargo-test": "ok"}, verify_end=None).verdict()
        self.assertEqual([t for t, _ in v.new], ["step:verify_patch"])
        # Stopped during cargo-test: its log is there, its step line is not (a real case, 927c0ee).
        cut = "\n".join(binary(running("src/lib.rs", "vigil_a"), [("place::tests::plain", "ok")])[:4])
        v = Run(self, cargo=cut, verify={"cargo-check": "ok"}, verify_end=None).verdict()
        self.assertEqual([t for t, _ in v.new], ["cargo:vigil_a/src/lib.rs", "cargo-run:no doc tests", "step:verify_patch"])

    def test_a_verify_of_another_run_is_refused(self):
        r = Run(self, cargo=cargo_log(), verify={"cargo-test": "ok"})
        with self.assertRaisesRegex(ef.LogError, "says cargo-test ok"):
            r.verdict()
        r.verify.write_text(r.verify.read_text().replace("HEAD abc1234", "HEAD fff0000"))
        with self.assertRaisesRegex(ef.LogError, "another HEAD"):
            r.verdict()
        r = Run(self, cargo=cargo_log(), verify={"cargo-test": "FAIL"})
        r.verify.write_text(r.verify.read_text().replace(str(r.logdir), "/s/logs/abc1234-090909"))
        with self.assertRaisesRegex(ef.LogError, "another run"):
            r.verdict()
        r = Run(self, cargo=cargo_log(), verify={"cargo-check": "ok"})
        with self.assertRaisesRegex(ef.LogError, "no cargo-test step"):
            r.verdict()


FD = DATA / "fire-doors-273779f2"


def fd_blocks() -> list[str]:
    return ef.gate_lines((FD / "ratchet.log").read_text())


def gate_entries(blocks: list[str], keys: dict[str, str] | None = None) -> str:
    return "".join(entry(ef.gate_id(line, keys), "phase-B generated hardware files excluded (D1), regenerated in "
                         "phase C", "N-06") for line in blocks)


def block(key: str, fid: str = "NEW", check: str = "provenance", message: str = "input sha256 does not match",
          why: str = "new finding") -> str:
    return f"BLOCK   {fid} {check}: {key}: {message} ({why})"


class TestGate(unittest.TestCase):
    """The gate step: one id per BLOCK line; a block already on HEAD is never this commit's NEW."""

    def setUp(self):
        self.blocks = fd_blocks()
        self.results = (FD / "integrity.json").read_text()
        self.assertEqual(len(self.blocks), 15)

    def test_the_real_fire_doors_blocks_have_one_id_each(self):
        ids = [ef.gate_id(line) for line in self.blocks]
        self.assertEqual(len(set(ids)), 15)
        self.assertIn("gate:NEW provenance: hardware/manifest.json:code/crates/vigil-hw/src/asm.rs", ids)
        self.assertIn("gate:NEW provenance: hardware/manifest.json:hardware/robot/mujoco_checks.json", ids)
        for tid in ids:
            self.assertIsNone(ef.id_error(tid), tid)
            self.assertNotIn("sha256", tid)

    def test_15_listed_is_0_new(self):
        r = Run(self, expected=gate_entries(self.blocks)).gate(self.blocks, [], self.blocks, self.results)
        code, out, _ = r.main()
        self.assertEqual(code, 0)
        self.assertEqual(out.splitlines()[-1], "expected-failures: 0 new, 15 expected still failing, 0 fixed, 0 not run")

    def test_14_listed_is_1_new(self):
        r = Run(self, expected=gate_entries(self.blocks[1:])).gate(self.blocks, [], self.blocks, self.results)
        code, out, _ = r.main()
        self.assertEqual(code, 1)
        self.assertIn(f"NEW       {ef.gate_id(self.blocks[0])}  (input sha256 does not match (new finding))", out)
        self.assertEqual(out.splitlines()[-1], "expected-failures: 1 new, 14 expected still failing, 0 fixed, 0 not run")

    def test_one_more_block_is_1_new(self):
        extra = block("hardware/manifest.json:code/crates/vigil-hw/src/harness.rs")
        both = self.blocks + [extra]
        v = Run(self, expected=gate_entries(self.blocks)).gate(both, [], both).verdict()
        self.assertEqual(v.new, [("gate:NEW provenance: hardware/manifest.json:code/crates/vigil-hw/src/harness.rs",
                                  "input sha256 does not match (new finding)")])
        self.assertEqual(v.summary(), "expected-failures: 1 new, 15 expected still failing, 0 fixed, 0 not run")

    def test_the_real_ratchet_output_read_directly(self):
        r = Run(self, expected=gate_entries(self.blocks[1:]))
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = ef.main(["--gate-log", str(FD / "ratchet.log"), "--gate-results", str(FD / "integrity.json"),
                            "--expected", str(r.expected)])
        self.assertEqual(code, 1)
        self.assertEqual(out.getvalue().splitlines()[-1],
                         "expected-failures: 1 new, 14 expected still failing, 0 fixed, 0 not run")
        # The NEW failures as entries: read back, they are the 15 expected.
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            code = ef.main(["--gate-log", str(FD / "ratchet.log"), "--expected", str(r.expected), "--new-as-entries",
                            "phase-B generated hardware files excluded (D1), regenerated in phase C | N-06"])
        self.assertEqual(code, 0)
        self.assertEqual(out.getvalue().splitlines(), gate_entries(self.blocks[:1]).splitlines())

    def test_blocks_already_on_head_are_not_new_and_still_fail(self):
        # The next phase-B commit: HEAD has the 15, the patch adds none, the tree still has them.
        r = Run(self).gate([], self.blocks, self.blocks, self.results)
        self.assertEqual(r.verdict().summary(), "expected-failures: 0 new, 0 expected still failing, 0 fixed, 0 not run")
        r = Run(self, expected=gate_entries(self.blocks)).gate([], self.blocks, self.blocks, self.results)
        self.assertEqual(r.verdict().summary(), "expected-failures: 0 new, 15 expected still failing, 0 fixed, 0 not run")

    def test_blocks_gone_from_the_tree_are_fixed(self):
        # Phase C's data step: HEAD has the 15, the patched tree none.
        r = Run(self, expected=gate_entries(self.blocks)).gate([], self.blocks, [])
        self.assertEqual(r.verdict().summary(), "expected-failures: 0 new, 0 expected still failing, 15 fixed, 0 not run")
        # Neither on HEAD nor added: gone, with or without the gate run.
        r = Run(self, expected=gate_entries(self.blocks)).gate([], [], None)
        self.assertEqual(r.verdict().summary(), "expected-failures: 0 new, 0 expected still failing, 15 fixed, 0 not run")

    def test_a_block_on_head_is_never_fixed_without_the_patched_run(self):
        r = Run(self, expected=gate_entries(self.blocks)).gate([], self.blocks, self.blocks, found=False)
        v = r.verdict()
        self.assertEqual(v.summary(), "expected-failures: 0 new, 0 expected still failing, 0 fixed, 15 not run")
        self.assertIn("already on HEAD", v.not_run[0][1])
        # No baseline file either, and HEAD has blocks: nothing not added can be called fixed.
        r = Run(self, expected=gate_entries(self.blocks)).gate([], None, None, on_head=15)
        v = r.verdict()
        self.assertEqual(v.summary(), "expected-failures: 0 new, 0 expected still failing, 0 fixed, 15 not run")
        self.assertIn("baseline was not found", v.not_run[0][1])

    def test_the_patched_run_is_found_by_the_log_dirs_time_without_an_earlier_step(self):
        # An older verify (no browser-gl step) left only gate-integrity.log: the window opens a second
        # after the log dir's name, so HEAD's baseline run (just before it) is not taken.
        r = Run(self, expected=gate_entries(self.blocks)).gate([], self.blocks, self.blocks, earlier_step=False)
        self.assertEqual(r.verdict().summary(), "expected-failures: 0 new, 15 expected still failing, 0 fixed, 0 not run")
        r = Run(self, expected=gate_entries(self.blocks)).gate([], self.blocks, [], earlier_step=False)
        self.assertEqual(r.verdict().summary(), "expected-failures: 0 new, 0 expected still failing, 15 fixed, 0 not run")

    def test_more_than_the_40_lines_gate_sh_prints(self):
        many = [block(f"hardware/manifest.json:code/crates/vigil-hw/src/m{n:02}.rs") for n in range(45)]
        v = Run(self).gate(many[:40], [], many).verdict()
        self.assertEqual(len(v.new), 45)

    def test_the_exact_key_from_the_results(self):
        key = "status:The device links: Noise IK over TCP"
        line = block(key, "REAL-01", "readme", "says it ran on QNX without naming QEMU", "REAL-01 is not open")
        results = json.dumps({"ran": ["readme"], "findings": [
            {"id": "REAL-01", "check": "readme", "key": key, "message": "says it ran on QNX without naming QEMU"}]})
        v = Run(self).gate([line], [], [line], results).verdict()
        self.assertEqual([t for t, _ in v.new], [f"gate:REAL-01 readme: {key}"])
        v = Run(self).gate([line], [], [line]).verdict()           # no results: the key ends at its first ': '
        self.assertEqual([t for t, _ in v.new], ["gate:REAL-01 readme: status:The device links"])

    def test_counts_that_disagree_are_refused(self):
        r = Run(self).gate(self.blocks[:2], [], self.blocks[:2])
        (r.logdir / "gate-integrity.log").write_text(
            (r.logdir / "gate-integrity.log").read_text().replace("adds 2", "adds 3"))
        with self.assertRaisesRegex(ef.LogError, "adds 3 line"):
            r.verdict()
        r = Run(self).gate([], self.blocks[:2], self.blocks[:2], on_head=3)
        with self.assertRaisesRegex(ef.LogError, "HEAD blocks on 3"):
            r.verdict()

    def test_step_gate_integrity_only_without_a_block(self):
        lines = self.blocks[:2]
        r = Run(self, verify={"gate-integrity": "FAIL"}).gate(lines, [], lines)
        self.assertEqual([t for t, _ in r.verdict().new], [ef.gate_id(line) for line in lines])
        r = Run(self, verify={"gate-integrity": "FAIL"},
                gate_log="verify_patch: the gate did not run: gate: ERROR: no node_modules\n")
        v = r.verdict()
        self.assertEqual([t for t, _ in v.new], ["step:gate-integrity"])
        r = Run(self, gate_log="", expected=gate_entries(lines))
        v = r.verdict()
        self.assertEqual([t for t, _ in v.new], ["step:gate-integrity"])
        self.assertIn("did not finish", v.not_run[0][1])

    def test_the_verify_logs_gate_lines_must_be_this_runs(self):
        r = Run(self, verify={"gate-integrity": "FAIL"}).gate(self.blocks[:1], [], self.blocks[:1])
        r.verify.write_text(r.verify.read_text() + self.blocks[1] + "\n")
        with self.assertRaisesRegex(ef.LogError, "gate lines"):
            r.verdict()


HITCH = "hardware/manifest.json:code/crates/vigil-hw/src/hitch.rs"
HITCH_ID = f"gate:NEW provenance: {HITCH}"
HITCH_HEAD = block(HITCH)                                   # HEAD d09dd93c's baseline
HITCH_TREE = block(HITCH, message="input does not exist")   # B43's tree, which deletes hitch.rs
HARNESS = block("hardware/manifest.json:code/crates/vigil-hw/src/harness.rs")
ASM = block("hardware/manifest.json:code/crates/vigil-hw/src/asm.rs")
D1 = "an input of web/public/hardware/manifest.json; regenerated at phase C's hardware export (D1)"


class TestGateChangedMessage(unittest.TestCase):
    """A finding whose message changed between HEAD's baseline and the patched tree keeps its id, and
    is scored on the tree's line (B52). B43 deletes hitch.rs: HEAD's line says "input sha256 does not
    match", the tree's "input does not exist", one id. Two lines with one id within one set are still
    refused. Synthetic lines after B43-R's ratchet run (code/target-carehome/b43-r), read both ways:
    a ratchet's output with --gate-baseline (as B43-R ran it), and a verify_patch log dir (HEAD's
    baseline file, gate-integrity.log, the patched tree's gate run, gate-lines.txt, verify.log)."""
    BASELINE = [ASM, HITCH_HEAD]
    TREE = [ASM, HARNESS, HITCH_TREE]
    ADDED = [HARNESS, HITCH_TREE]          # verify_patch's comm -13 lists the changed line as added
    ENTRIES = entry(HITCH_ID, D1, "plan:regen2-D1") + entry(ef.gate_id(HARNESS), D1, "plan:regen2-D1")

    def ratchet(self, tree: list[str], baseline: list[str]) -> tuple[Path, Path]:
        """A ratchet's output for the patched tree and HEAD's blocks, as B43-R wrote them."""
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        log, base = Path(tmp.name) / "ratchet-tree.log", Path(tmp.name) / "gate-baseline.txt"
        log.write_text("known   D-21 provenance: devices/manifest.json:generator\n"
                       + "".join(f"{line}\n" for line in tree) + "ratchet: 1 known\n")
        base.write_text("".join(f"{line}\n" for line in baseline))
        return log, base

    def gate_log(self, tree: list[str], baseline: list[str], expected: str) -> tuple[int, str, str]:
        """--gate-log RATCHET --gate-baseline FILE --expected FILE."""
        log, base = self.ratchet(tree, baseline)
        exp = log.parent / "expected_failures.txt"
        exp.write_text("# header\n" + expected)
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = ef.main(["--gate-log", str(log), "--gate-baseline", str(base), "--expected", str(exp)])
        return code, out.getvalue(), err.getvalue()

    def log_dir(self, expected: str, added: list[str] | None = None, found: bool = True) -> Run:
        """verify_patch's run of the same patch: its gate step failed, listing the blocks it adds."""
        added = self.ADDED if added is None else added
        r = Run(self, expected=expected, verify={"gate-integrity": "FAIL"}).gate(added, self.BASELINE, self.TREE,
                                                                                 found=found)
        (r.logdir / "gate-lines.txt").write_text("".join(f"{line}\n" for line in self.TREE))
        step = f"(log: {r.logdir}/gate-integrity.log)\n"
        r.verify.write_text(r.verify.read_text().replace(step, step + (r.logdir / "gate-integrity.log").read_text()))
        return r

    def test_a_changed_message_is_one_finding_scored_on_the_trees_line(self):
        """T-CHANGED: hitch.rs's two messages are one finding, EXPECTED, scored on the tree's line."""
        code, out, err = self.gate_log(self.TREE, self.BASELINE, self.ENTRIES)
        self.assertEqual((code, err), (0, ""))
        self.assertIn(f"EXPECTED  {HITCH_ID} | {D1} | plan:regen2-D1", out)
        self.assertIn("gate-integrity: this commit adds 2 block(s); HEAD has 2; the patched tree has 3", out)
        self.assertEqual(out.splitlines()[-1], "expected-failures: 0 new, 2 expected still failing, 0 fixed, 0 not run")
        # The gate step scores the tree's line: failing under the one id (a block this commit adds), not held.
        run = ef.read_gate_log(*self.ratchet(self.TREE, self.BASELINE), [])
        self.assertEqual(run.failing, {HITCH_ID: "input does not exist (new finding)",
                                       ef.gate_id(HARNESS): "input sha256 does not match (new finding)"})
        self.assertEqual(run.held, {ef.gate_id(ASM)})
        # The same through verify_patch's log dir: with the tree's gate run; with the step listing only
        # HARNESS (the tree's run has hitch.rs's line, which is not on HEAD's: still added, never held);
        # and without the tree's run (the added lines are the tree's).
        for added, found in [(None, True), ([HARNESS], True), (None, False)]:
            with self.subTest(added=added, found=found):
                code, out, err = self.log_dir(self.ENTRIES, added, found).main()
                self.assertEqual((code, err), (0, ""))
                self.assertIn(f"EXPECTED  {HITCH_ID} | ", out)
                self.assertEqual(out.splitlines()[-1],
                                 "expected-failures: 0 new, 2 expected still failing, 0 fixed, 0 not run")

    def test_a_changed_message_without_an_entry_is_new_with_the_trees_text(self):
        """T-CHANGED, no entry for hitch.rs: NEW, with the tree's message."""
        expected = entry(ef.gate_id(HARNESS), D1, "plan:regen2-D1")
        runs = [self.gate_log(self.TREE, self.BASELINE, expected), self.log_dir(expected).main()]
        for code, out, err in runs:
            self.assertEqual((code, err), (1, ""))
            self.assertIn(f"NEW       {HITCH_ID}  (input does not exist (new finding))", out)
            self.assertNotIn("input sha256 does not match", out)
            self.assertEqual(out.splitlines()[-1],
                             "expected-failures: 1 new, 1 expected still failing, 0 fixed, 0 not run")

    def test_two_lines_with_one_id_in_one_set_are_still_refused(self):
        """T-SAME-SET: two lines with one id in the tree's blocks, the added ones or HEAD's baseline: exit 2."""
        refused = "two gate lines give the id " + re.escape(HITCH_ID) + ": .+ / .+"
        for tree, baseline in [(self.TREE + [HITCH_HEAD], self.BASELINE),                   # the tree's
                               ([ASM, HITCH_TREE], self.BASELINE + [HITCH_TREE])]:           # HEAD's baseline
            with self.subTest(tree=tree, baseline=baseline):
                code, out, err = self.gate_log(tree, baseline, self.ENTRIES)
                self.assertEqual((code, out), (2, ""))
                self.assertRegex(err, "^expected-failures: ERROR: .*" + refused)
        # verify_patch's log dir: the added ones (no tree run), and HEAD's baseline (with the tree's run)
        for which, r in [("added", Run(self, expected=self.ENTRIES).gate([HITCH_HEAD, HITCH_TREE], [ASM], None)),
                         ("baseline", Run(self, expected=self.ENTRIES).gate([HARNESS], self.BASELINE + [HITCH_TREE],
                                                                            self.TREE))]:
            with self.subTest(which), self.assertRaisesRegex(ef.LogError, refused):
                r.verdict()


SYNC_BLOCK = ("BLOCK   E-18 perception-sync: web/public/perception/report.json: tools/perception/sync_web.py --check "
              "failed: check: 1 problem(s) (E-18 is open, but this instance is new)")


class TestSyncSteps(unittest.TestCase):
    """verify_patch's sync steps (perception-sync, humans-sync, devices-sync): ordinary steps."""

    def run_with_sync(self, expected: str = "", perception: str = "FAIL") -> Run:
        """A verify of the new shape: one gate run, gate-integrity clean, perception-sync blocking."""
        r = Run(self, expected=expected, verify={}).gate([], [], [SYNC_BLOCK])
        baseline = next((r.scratch / "gate-baseline").glob("abc1234*.txt"))
        baseline.write_text("# gate steps: integrity,clones,perception-sync,humans-sync,devices-sync\n")
        sync_log = ("HEAD already blocks on 0 line(s); this patch adds 1\nperception-sync: the patched tree's published "
                    "copy is not what its sync tool makes from the sources now; run the tool and commit its output "
                    f"(each line names it):\n{SYNC_BLOCK}\n") if perception == "FAIL" else NO_BLOCKS
        for name, text in [("perception-sync", sync_log), ("humans-sync", NO_BLOCKS), ("devices-sync", NO_BLOCKS)]:
            (r.logdir / f"{name}.log").write_text(text)
            ef_utime(r.logdir / f"{name}.log", T0 + 30)       # after the gate-integrity step
        # verify_patch's record of the patched tree's one gate run (what an ok sync step is judged on)
        (r.logdir / "gate-lines.txt").write_text(f"{SYNC_BLOCK}\n" if perception == "FAIL" else "")
        tail = sync_log if perception == "FAIL" else ""
        r.verify.write_text(
            "gate: using node_modules from /s/web/node_modules\n"
            "verify_patch: HEAD abc1234 + code/target-x/out/p.patch\n"
            "  ok    browser-gl\n  ok    gate-integrity\n"
            + (f"  FAIL  perception-sync (log: {r.logdir}/perception-sync.log)\n{tail}" if perception == "FAIL"
               else "  ok    perception-sync\n")
            + "  ok    humans-sync\n  ok    devices-sync\n"
            "  skip  not run at verify (evidence-sync, ~18 min; the deploy gate runs it)\n"
            f"verify_patch: {'FAIL' if perception == 'FAIL' else 'PASS'}\n")
        return r

    def test_a_failing_sync_step_is_step_perception_sync(self):
        code, out, err = self.run_with_sync().main()
        self.assertEqual((code, err), (1, ""))
        self.assertIn("NEW       step:perception-sync  (the step failed)", out)
        self.assertNotIn("gate:", out)        # its block is the sync step's, not gate-integrity's
        # The patched tree's run was found; its perception-sync line is not counted for gate-integrity.
        self.assertIn("gate-integrity: this commit adds 0 block(s); HEAD has 0; the patched tree has 0", out)
        self.assertEqual(out.splitlines()[-1], "expected-failures: 1 new, 0 expected still failing, 0 fixed, 0 not run")

    def test_sync_steps_listed_and_passing(self):
        entries = entry("step:perception-sync", "report.json waits for the data step", "#108") + \
            entry("step:humans-sync", "the human copies", "#108")
        v = self.run_with_sync(entries).verdict()
        self.assertEqual(v.summary(), "expected-failures: 0 new, 1 expected still failing, 1 fixed, 0 not run")
        v = self.run_with_sync(entries, perception="ok").verdict()
        self.assertEqual(v.summary(), "expected-failures: 0 new, 0 expected still failing, 2 fixed, 0 not run")

    def test_the_sync_steps_are_verify_patchs(self):
        script = (ROOT / "tools/verify_patch.sh").read_text()
        m = re.search(r"^SYNC_STEPS=\((.*)\)$", script, re.M)
        self.assertIsNotNone(m, "tools/verify_patch.sh has no SYNC_STEPS")
        self.assertEqual(tuple(m.group(1).split()), ef.SYNC_STEPS)


B8B = DATA / "b8b-20b24b47"
DEVICES_SYNC = entry("step:devices-sync", "the web copies of rcu.json are regenerated at phase C", "plan:regen2-D1")


class TestSyncStepEntries(unittest.TestCase):
    """A sync step's ok means it added no block to HEAD's; its entry is judged on the patched tree's own
    gate run (gate-lines.txt). B8b's real run (testdata/b8b-20b24b47, see its SOURCE.txt)."""

    def b8b(self, expected: str = DEVICES_SYNC) -> tuple[Path, Path, Path]:
        """A copy of B8b's run: its log dir, verify log and an expected file."""
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name) / "b8b"
        shutil.copytree(B8B, root)
        exp = Path(tmp.name) / "expected.txt"
        exp.write_text("# header\n" + expected)
        return root / "logs/20b24b47-074723", root / "verify.log", exp

    def score(self, logdir: Path, verify: Path, exp: Path) -> ef.Verdict:
        return ef.report(logdir, exp, verify)[1]

    def test_a_sync_step_ok_on_a_tree_that_still_fails_it_is_expected(self):
        # (a) B8b: HEAD and the patched tree both have the two D-21 devices-sync lines; the step printed ok.
        logdir, verify, exp = self.b8b()
        self.assertIn("  ok    devices-sync", verify.read_text())
        self.assertEqual(len(ef.sync_lines(logdir, "devices-sync")), 2)
        v = self.score(logdir, verify, exp)
        self.assertEqual(v.summary(), "expected-failures: 0 new, 1 expected still failing, 0 fixed, 0 not run")
        # Unlisted, the same lines are HEAD's, not this commit's: never NEW.
        logdir, verify, exp = self.b8b(expected="")
        self.assertEqual(self.score(logdir, verify, exp).new, [])

    def test_a_real_fix_is_fixed(self):
        # (b) The patched tree's gate run has no devices-sync line, and the step ran ok.
        logdir, verify, exp = self.b8b()
        gl = logdir / "gate-lines.txt"
        gl.write_text("".join(line + "\n" for line in gl.read_text().splitlines() if " devices-sync: " not in line))
        v = self.score(logdir, verify, exp)
        self.assertEqual(v.summary(), "expected-failures: 0 new, 0 expected still failing, 1 fixed, 0 not run")

    def test_without_gate_lines_it_is_not_run(self):
        # (c) No gate-lines.txt: whether the patched tree still fails the sync is not known.
        logdir, verify, exp = self.b8b()
        (logdir / "gate-lines.txt").rename(logdir / "gate-lines.txt.gone")
        v = self.score(logdir, verify, exp)
        self.assertEqual(v.summary(), "expected-failures: 0 new, 0 expected still failing, 0 fixed, 1 not run")
        self.assertIn("no readable gate-lines.txt", v.not_run[0][1])

    def test_a_sync_step_a_patch_newly_fails_is_still_new(self):
        # (d) HEAD has no devices-sync line, the patch adds the two: the step FAILs, and with no entry it is NEW.
        logdir, verify, exp = self.b8b(expected="")
        base = next((logdir.parent.parent / "gate-baseline").glob("20b24b47*.txt"))
        base.write_text("".join(line + "\n" for line in base.read_text().splitlines() if " devices-sync: " not in line))
        added = ef.sync_lines(logdir, "devices-sync")
        (logdir / "devices-sync.log").write_text("HEAD already blocks on 0 line(s); this patch adds 2\n"
                                                 + "".join(line + "\n" for line in added))
        verify.write_text(verify.read_text().replace(
            "  ok    devices-sync\n", f"  FAIL  devices-sync (log: {logdir}/devices-sync.log)\n"
            "HEAD already blocks on 0 line(s); this patch adds 2\n" + "".join(line + "\n" for line in added)
        ).replace("verify_patch: PASS", "verify_patch: FAIL"))
        v = self.score(logdir, verify, exp)
        self.assertEqual([t for t, _ in v.new], ["step:devices-sync"])
        self.assertEqual(v.summary(), "expected-failures: 1 new, 0 expected still failing, 0 fixed, 0 not run")
        # Listed, the same failure is expected.
        exp.write_text("# header\n" + DEVICES_SYNC)
        self.assertEqual(self.score(logdir, verify, exp).summary(),
                         "expected-failures: 0 new, 1 expected still failing, 0 fixed, 0 not run")

    def test_other_steps_and_gate_ids_are_scored_as_before(self):
        # An ok step outside the sync steps still passes; a gate-integrity entry is scored as before (this
        # copy keeps no gate run dir, so a block already on HEAD is NOT RUN, never FIXED).
        logdir, verify, exp = self.b8b(expected=entry("step:browser-gl", "a browser launch", "#139") + entry(
            "gate:D-21 provenance: devices/manifest.json:code/crates/vigil-supervisor/plans/rcu.json", "phase B", "D-21"))
        v = self.score(logdir, verify, exp)
        self.assertEqual([e.test_id for e in v.fixed], ["step:browser-gl"])
        self.assertEqual([e.test_id for e, _ in v.not_run],
                         ["gate:D-21 provenance: devices/manifest.json:code/crates/vigil-supervisor/plans/rcu.json"])


class TestRealLogs(unittest.TestCase):
    """Excerpts of real verify_patch logs (see the module docstring)."""
    NODES = ("cargo:vigil_nodes/tests/exactly_once.rs::"
             "a_reply_the_network_stops_taking_frees_the_gateway_and_is_resent_from_its_cache")

    def test_cargo_excerpt(self):
        run = ef.read_cargo((DATA / "ee530c6-032546/cargo-test.log").read_text())
        self.assertEqual(run.failing, {self.NODES: "FAILED"})
        self.assertTrue(run.complete)
        self.assertEqual(len(run.ran), 20)
        self.assertEqual(len([t for t in run.passing if "::" in t]), 23 + 7 + 1 + 10 + 3 + 5 + 2 + 1 + 9 + 2 + 1 + 1)
        self.assertIn("cargo:vigil_cloud/tests/firewall.rs", run.passing)
        self.assertIn("cargo:index/api/index.rs", run.passing)      # vigil-cloud-vercel: no lib
        self.assertIn("cargo:vigil_nodes/src/bin/care-node.rs", run.passing)
        self.assertIn("cargo:vigil_nodes/tests/exactly_once.rs::"
                      "a_cut_secure_link_loses_and_repeats_nothing", run.passing)

    def test_cargo_excerpt_three_ways(self):
        logdir = DATA / "ee530c6-032546"
        with tempfile.TemporaryDirectory() as tmp:
            expected = Path(tmp) / "expected.txt"
            expected.write_text(entry(self.NODES, "the gateway's resend waits on the network fix", "#139")
                                + entry("cargo:vigil_nodes/tests/runtime.rs::"
                                        "radar_frames_through_the_feed_reach_the_uplink_as_in_process", "x", "N-05")
                                + entry("cargo:vigil_optics/src/lib.rs::moments::tests::x", "y", "N-05"))
            lines, v = ef.report(logdir, expected, None)
        self.assertEqual(v.summary(), "expected-failures: 0 new, 1 expected still failing, 1 fixed, 1 not run")
        self.assertIn("its test binary did not run", v.not_run[0][1])

    DOF = "cargo:vigil_mujoco/tests/engine.rs::dof_damping_write_sets_the_decay"

    def test_cargo_excerpt_split_by_mujoco_output(self):
        # verify-b34's engine.rs (#181): MuJoCo's warning split the test line; libtest's result says 18 passed.
        text = (DATA / "16c45da8-084459/cargo-test.log").read_text()
        lines = text.splitlines()
        self.assertTrue(lines[9].startswith("     Running tests/engine.rs ("))
        self.assertEqual(lines[14:17], ["WARNINGtest dof_damping_write_sets_the_decay ... : flex 'cloth' is not rigid "
                                        "and has no equality constraints or passive forces", "Element name 'cloth', id 0",
                                        "ok"])
        self.assertTrue(lines[34].startswith("test result: ok. 18 passed; 0 failed; 0 ignored;"))
        run = ef.read_cargo(text)
        engine = {t for t in run.passing if t.startswith("cargo:vigil_mujoco/tests/engine.rs::")}
        self.assertEqual(len(engine), 18)
        self.assertIn(self.DOF, engine)
        self.assertLessEqual({"cargo:vigil_mujoco/tests/engine.rs", "cargo:vigil_mujoco/src/lib.rs"}, run.passing)
        self.assertEqual(run.ignored, set())
        self.assertEqual(list(run.failing), ["cargo-run:no doc tests"])     # the excerpt ends before them
        self.assertEqual(run.note, "2 test binaries, 21 tests passed; 1 test line split by other output (line 15)")

    def test_cargo_excerpt_split_by_mujoco_output_three_ways(self):
        with tempfile.TemporaryDirectory() as tmp:
            expected = Path(tmp) / "expected.txt"
            expected.write_text(entry(self.DOF, "x", "#181") + entry("cargo-run:no doc tests", "an excerpt", "#181"))
            lines, v = ef.report(DATA / "16c45da8-084459", expected, None)
        self.assertEqual([e.test_id for e in v.fixed], [self.DOF])
        self.assertEqual(v.summary(), "expected-failures: 0 new, 1 expected still failing, 1 fixed, 0 not run")

    def test_vitest_log(self):
        run = ef.read_vitest((DATA / "cce24f7-222702/web-test.log").read_text())
        self.assertEqual(list(run.failing), [
            "vitest:tools/lib/previewServer.test.mjs > preview server > takes a free port by default, "
            "so servers started together never collide",
            "vitest:src/scene/people/points/skeletonPacked.test.ts > skeleton overlay of the packed characters > "
            "resident_female: hundreds of dots, 14 mm apart along the bones",
            "vitest:src/scene/people/points/skeletonPacked.test.ts > skeleton overlay of the packed characters > "
            "caregiver: hundreds of dots, 14 mm apart along the bones"])
        self.assertTrue(run.complete)
        self.assertEqual(run.passing, set())


class TestShipped(unittest.TestCase):
    """cargo-test-shipped (verify_patch --shipped-pkg): the shipped crates' own cargo test, read as
    cargo-test is and by the same test ids, so a listed per-test failure in it is EXPECTED, not the
    step's own NEW."""

    def shipped(self, expected: str = "") -> Run:
        run = Run(self, cargo=cargo_log(), expected=expected, verify={"cargo-test": "FAIL", "cargo-test-shipped": "FAIL"})
        (run.logdir / ef.SHIPPED_LOG).write_text("feature-firewall: off in -p vigil-a: sim-checkpoint\n" + cargo_log())
        return run

    def test_a_listed_failure_in_the_shipped_run_is_expected_by_its_test_id(self):
        code, out, _ = self.shipped(entry(A_FAIL)).main()
        self.assertEqual(code, 0, out)
        self.assertNotIn("step:cargo-test-shipped", out)
        self.assertIn("  cargo-test-shipped: ", out)
        self.assertEqual(out.splitlines()[-1], "expected-failures: 0 new, 1 expected still failing, 0 fixed, 0 not run")

    def test_an_unlisted_failure_in_the_shipped_run_is_new_by_its_test_id(self):
        code, out, _ = self.shipped().main()
        self.assertEqual(code, 1)
        self.assertIn(f"NEW       {A_FAIL}  (FAILED)", out)
        self.assertNotIn("step:cargo-test-shipped", out)

    def test_a_run_without_it_reports_as_before(self):
        code, out, _ = Run(self, cargo=cargo_log(), expected=entry(A_FAIL)).main()
        self.assertEqual(code, 0)
        self.assertNotIn("cargo-test-shipped", out)


class TestGateStepFailed(unittest.TestCase):
    """verify_patch's "gate step <name>: ..." line in gate-integrity.log: a step of the gate run that
    failed or did not run (a ratchet that crashed, a step with no summary line) fails the gate step as
    step:gate-integrity, scored like any step, and a block it also adds never hides it."""

    LINE = ("gate step ratchet: did not finish (FAIL  ratchet (KeyError: 'findings'); "
            "its log has 0 BLOCK and 0 CONFIG line(s))")
    BLOCK = "BLOCK   DUP-02 clones: a ~ b: 1 clone(s) (DUP-02 is open, but this instance is new)"

    def test_it_is_new_unless_listed(self):
        run = Run(self, gate_log=NO_BLOCKS + self.LINE + "\n", verify={"gate-integrity": "FAIL"})
        code, out, _ = run.main()
        self.assertEqual(code, 1)
        self.assertIn(f"NEW       step:gate-integrity  ({self.LINE})", out)
        run = Run(self, gate_log=NO_BLOCKS + self.LINE + "\n", verify={"gate-integrity": "FAIL"},
                  expected=entry("step:gate-integrity"))
        self.assertEqual(run.main()[0], 0)

    def test_an_expected_block_does_not_hide_it(self):
        log = f"HEAD already blocks on 0 line(s); this patch adds 1\n{self.BLOCK}\n{self.LINE}\n"
        run = Run(self, gate_log=log, verify={"gate-integrity": "FAIL"}, expected=entry("gate:DUP-02 clones: a ~ b"))
        code, out, _ = run.main()
        self.assertEqual(code, 1, out)
        self.assertIn("EXPECTED  gate:DUP-02 clones: a ~ b", out)
        self.assertIn("NEW       step:gate-integrity", out)


if __name__ == "__main__":
    unittest.main()
