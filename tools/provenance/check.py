#!/usr/bin/env python3
"""Integrity checks for the Vigil tree, and the ratchet that turns them into a deploy gate.

  check.py run [--root R] [--only a,b] --out results.json      run checks, write findings
  check.py vitest --json vitest.json --out results.json         findings from the audit tests
                                                                 (test names start with "[A-01]")
  check.py cargo --log test.log --out results.json              findings from the ignored audit
                                                                 Rust tests (audit_b_05_... names)
  check.py ratchet --open docs/audit/<date>/open.json results.json...
                                                                 exit 1 on any new failure (not in
                                                                 open.json); fixed instances are
                                                                 reported as resolved, never block
  check.py prune --open docs/audit/<date>/open.json results.json...
                                                                 rewrite open.json without the
                                                                 resolved instances
  check.py suggest [--routing ROUTING.md --ledger LEDGER.md] results.json...
                                                                 open.json for the findings, owner from
                                                                 the routing, why from the ledger's fix
  check.py wrap --name N --id X [--id-map p=X,...] --out r.json -- CMD...
                                                                 a sync tool's --check as findings
  check.py score-quotes --message FILE [--root R]               a commit message's score quotes
  check.py list                                                  the checks and what they cover
  check.py --check                                               self-test (unit tests)

A results file is {"ran": [check names], "findings": [Finding...]}. tools/gate.sh runs
all of this against a clean export of HEAD.
"""
from __future__ import annotations

import argparse
import json
import re
import sys
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import bom_checks  # noqa: E402
import code_checks  # noqa: E402
import data_checks  # noqa: E402
import docs_checks  # noqa: E402
import ratchet  # noqa: E402
import trace_checks  # noqa: E402
from findings import NEW, Finding  # noqa: E402

ROOT = HERE.parents[1]
CHECKS = {**data_checks.CHECKS, **docs_checks.CHECKS, **code_checks.CHECKS, **bom_checks.CHECKS, **trace_checks.CHECKS}
EXTERNAL = {
    "audit-tests": "data-backed UI tests over web/public (vitest, web/audit)",
    "firewall-test": "ignored audit_* cargo tests, each mapped to its ledger id (audit_<x>_<n> → X-n)",
    "claims": "page probe: capability claims and screenshot assertions (web/tools/probe_claims.mjs)",
    "layout": "page probe: text clipped, overflowing, squeezed or covered, SVG text shortened, outside its box or touching another, SVGs wider than their box, HTML text a script shortened, and boxes scrolling down and sideways or in too small a window, at 1600 px, a phone's 390 px and each page's own breakpoints, with each bubble and menu hidden at rest opened (web/tools/probe_layout.mjs)",
    "evidence-sync": "tools/web_evidence/sync.py --check (QNX and radar evidence vs their sources), via wrap",
    "perception-sync": "tools/perception/sync_web.py --check (Perception page report), via wrap",
    "humans-sync": "tools/humans/sync_web.py --check (web copies of the human models), via wrap",
    "devices-sync": "tools/devices/sync_web.py --check (System page device results), via wrap",
    "ts-sync": "tools/contract/ts_sync.py --check (generated contract TS and JSON vs a fresh export), via wrap",
    "clones": "duplicate code (jscpd over web/src and code/crates, one finding per file pair), via jscpd",
}

CLONE_ID = "DUP-02"
"""Code clones: one known instance per file pair present when the check landed; any new pair blocks."""


def cmd_jscpd(args) -> int:
    """jscpd's JSON report -> findings, keyed by the sorted pair of files a clone spans."""
    if not args.report.is_file():
        print(f"jscpd: no report at {args.report} (did jscpd run?)", file=sys.stderr)
        return 1
    doc = json.loads(args.report.read_text())
    pairs: dict[str, list[dict]] = {}
    for d in doc.get("duplicates", []):
        a = f"{args.prefix_for(d['firstFile']['name'])}"
        b = f"{args.prefix_for(d['secondFile']['name'])}"
        pairs.setdefault(" ~ ".join(sorted([a, b])), []).append(d)
    found = [Finding(CLONE_ID, "clones", key,
                     f"{len(ds)} clone(s), {sum(int(x.get('lines', 0)) for x in ds)} lines "
                     f"(first at {ds[0]['firstFile']['name']}:{ds[0]['firstFile'].get('start')})")
             for key, ds in sorted(pairs.items())]
    write_results(args.out, ["clones"], found)
    print(f"clones: {len(found)} file pair(s) with clones")
    return 0

WRAP_LINE = re.compile(r"^(DIFFERS|MISSING|STALE)\s+(\S+)", re.M)


def cmd_wrap(args) -> int:
    """Run a sync tool's --check; turn a failure into findings (one per DIFFERS/MISSING/STALE path)."""
    import subprocess
    if args.cmd[:1] == ["--"]:
        args.cmd = args.cmd[1:]
    if not args.cmd:
        print("wrap: give the command after --", file=sys.stderr)
        return 2
    p = subprocess.run(args.cmd, capture_output=True, text=True, cwd=args.cwd)
    out = (p.stdout or "") + (p.stderr or "")
    sys.stdout.write(out)
    ids = dict(pair.split("=", 1) for pair in args.id_map.split(",") if pair) if args.id_map else {}
    found = []
    if p.returncode != 0:
        paths = [m.group(2) for m in WRAP_LINE.finditer(out)]
        for path in paths or [args.name]:
            fid = next((i for prefix, i in sorted(ids.items(), key=lambda x: -len(x[0])) if path.startswith(prefix)),
                       args.id)
            tail = next((l for l in reversed(out.strip().splitlines()) if l.strip()), "failed")
            what = args.label or " ".join(args.cmd[-2:])
            found.append(Finding(fid, args.name, path, f"{what} failed: {tail[:200]}"))
    write_results(args.out, [args.name], found)
    print(f"{args.name}: {len(found)} finding(s)")
    return 0
ALL_CHECKS = set(CHECKS) | set(EXTERNAL)


def write_results(path: Path, ran: list[str], findings: list[Finding]) -> None:
    path.write_text(json.dumps({"ran": ran, "findings": [json.loads(f.to_json()) for f in findings]}, indent=1) + "\n")


def read_results(paths: list[Path]) -> tuple[set[str], list[Finding]]:
    ran: set[str] = set()
    found: list[Finding] = []
    for p in paths:
        doc = json.loads(p.read_text())
        ran |= set(doc.get("ran", []))
        found += [Finding(**f) for f in doc.get("findings", [])]
    return ran, found


def cmd_run(args) -> int:
    names = args.only.split(",") if args.only else list(CHECKS)
    unknown = [n for n in names if n not in CHECKS]
    if unknown:
        print(f"unknown check(s): {', '.join(unknown)}", file=sys.stderr)
        return 2
    found: list[Finding] = []
    for n in names:
        got = CHECKS[n](args.root)
        print(f"ran  {n}: {len(got)} finding(s)")
        found += got
    for f in found:
        print(f.line())
    write_results(args.out, names, found)
    return 0


ID_IN_NAME = re.compile(r"\[([A-Z]-\d+)\]")


def cmd_vitest(args) -> int:
    doc = json.loads(args.json.read_text())
    found = []
    for suite in doc.get("testResults", []):
        for t in suite.get("assertionResults", []):
            if t.get("status") != "failed":
                continue
            name = " > ".join(t.get("ancestorTitles", []) + [t.get("title", "")])
            m = ID_IN_NAME.search(name)
            msg = (t.get("failureMessages") or [""])[0].splitlines()[0][:300] if t.get("failureMessages") else "failed"
            found.append(Finding(m.group(1) if m else NEW, "audit-tests", name, msg))
    if doc.get("numFailedTestSuites", 0) and not found:
        found.append(Finding(NEW, "audit-tests", "suite", "an audit test file failed to load"))
    write_results(args.out, ["audit-tests"], found)
    print(f"audit-tests: {len(found)} failing")
    return 0


# A failing test as libtest reports it: verbose "test NAME ... FAILED", or terse "NAME --- FAILED"
# (what `cargo test -q`, the gate's form, prints). The failures list and the "---- NAME stdout ----"
# headers repeat the name without "FAILED", so they never count again.
CARGO_FAILED = re.compile(r"^(?:test )?(\S+) (?:\.\.\.|---) FAILED$", re.M)
CARGO_AUDIT = re.compile(r"(?:^|::)audit_([a-z])_(\d+)\w*$")


def cargo_findings(log: str) -> list[Finding]:
    """One finding per failing audit_<x>_<n> test (id X-n, the test's name its key), and NEW "build"
    when the tests did not build or any other test failed."""
    found, others = [], []
    for m in CARGO_FAILED.finditer(log):
        a = CARGO_AUDIT.search(m.group(1))
        if a:
            found.append(Finding(f"{a.group(1).upper()}-{a.group(2)}", "firewall-test", m.group(1), "audit test failed"))
        else:
            others.append(m.group(1))
    if "error[" in log or others or ("test result: FAILED" in log and not found):
        found.append(Finding(NEW, "firewall-test", "build", "the audit tests did not build or failed outside audit_* tests"))
    return found


def cmd_cargo(args) -> int:
    found = cargo_findings(args.log.read_text(errors="replace"))
    write_results(args.out, ["firewall-test"], found)
    print(f"firewall-test: {len(found)} failing")
    return 0


def cmd_ratchet(args) -> int:
    ran, found = read_results(args.results)
    entries, errors = ratchet.load_open(args.open, args.root, ALL_CHECKS)
    v = ratchet.judge(found, entries, ran, errors)
    for e in v.config_errors:
        print(f"CONFIG  {e}")
    for f in v.known:
        print(f"known   {f.id} {f.check}: {f.key}")
    for f, why in v.blocking:
        print(f"BLOCK   {f.id} {f.check}: {f.key}: {f.message} ({why})")
    for fid in v.closable:
        print(f"resolved {fid}: every instance passes now (tools/gate.sh --prune-open drops it)")
    for fid, key in v.stale_keys:
        if fid not in v.closable:
            print(f"resolved {fid} {key}: passes now (tools/gate.sh --prune-open drops it)")
    resolved = len(v.closable) + sum(fid not in v.closable for fid, _ in v.stale_keys)
    print(f"ratchet: {len(v.known)} known, {len(v.blocking)} blocking, {resolved} resolved"
          + ("" if v.ok else " -> BLOCKED"))
    return 0 if v.ok else 1


def cmd_prune(args) -> int:
    ran, found = read_results(args.results)
    entries, errors = ratchet.load_open(args.open, args.root, ALL_CHECKS)
    if errors:
        print("\n".join(errors))
        return 1
    v = ratchet.judge(found, entries, ran, errors)
    doc, removed = ratchet.prune(json.loads(args.open.read_text()), v)
    args.open.write_text(json.dumps(doc, indent=1, ensure_ascii=False) + "\n")
    print(f"prune: removed {removed} resolved instance(s) or id(s); {len(doc['open'])} ids still open in {args.open}")
    return 0


def cmd_suggest(args) -> int:
    _, found = read_results(args.results)
    owners = ratchet.routing_owners(args.routing) if args.routing else None
    fixes = ratchet.ledger_fixes(args.ledger) if args.ledger else None
    suggested = ratchet.suggest(found, owners, fixes)
    if args.into:
        if not args.ids:
            print("suggest: --into needs --ids (the ids whose entries to replace)", file=sys.stderr)
            return 2
        doc = ratchet.merge_ids(json.loads(args.into.read_text()), suggested, args.ids.split(","))
    else:
        doc = {"ledger": args.ledger_ref, "open": suggested}
    print(json.dumps(doc, indent=1, ensure_ascii=False))
    return 0


def cmd_score_quotes(args) -> int:
    found = docs_checks.check_score_quotes(args.root, args.message)
    for f in found:
        print(f.line())
    return 1 if found else 0


def cmd_list(_args) -> int:
    for name, fn in sorted(CHECKS.items()):
        doc = (sys.modules[fn.__module__].__doc__ or "").strip().splitlines()[0]
        print(f"{name:15s} {fn.__module__}: {doc}")
    for name, what in sorted(EXTERNAL.items()):
        print(f"{name:15s} {what}")
    return 0


def self_test() -> int:
    suite = unittest.defaultTestLoader.discover(str(HERE), pattern="test_*.py", top_level_dir=str(HERE))
    ok = unittest.TextTestRunner(verbosity=1).run(suite).wasSuccessful()
    print("check: OK" if ok else "check: FAILED")
    return 0 if ok else 1


def main(argv: list[str] | None = None) -> int:
    argv = sys.argv[1:] if argv is None else argv
    if argv == ["--check"]:
        return self_test()
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    p = sub.add_parser("run")
    p.add_argument("--root", type=Path, default=ROOT)
    p.add_argument("--only", default="")
    p.add_argument("--out", type=Path, required=True)
    p.set_defaults(fn=cmd_run)
    p = sub.add_parser("vitest")
    p.add_argument("--json", type=Path, required=True)
    p.add_argument("--out", type=Path, required=True)
    p.set_defaults(fn=cmd_vitest)
    p = sub.add_parser("cargo")
    p.add_argument("--log", type=Path, required=True)
    p.add_argument("--out", type=Path, required=True)
    p.set_defaults(fn=cmd_cargo)
    p = sub.add_parser("ratchet")
    p.add_argument("--open", type=Path, required=True)
    p.add_argument("--root", type=Path, default=ROOT)
    p.add_argument("results", type=Path, nargs="+")
    p.set_defaults(fn=cmd_ratchet)
    p = sub.add_parser("jscpd")
    p.add_argument("--report", type=Path, required=True, help="jscpd-report.json")
    p.add_argument("--out", type=Path, required=True)
    p.set_defaults(fn=cmd_jscpd, prefix_for=lambda name: name)
    p = sub.add_parser("wrap")
    p.add_argument("--name", required=True, help="the check name (an EXTERNAL check)")
    p.add_argument("--id", required=True, help="ledger id of a failure")
    p.add_argument("--id-map", default="", help="path-prefix=id pairs, comma-separated, for per-path ids")
    p.add_argument("--cwd", type=Path, default=None)
    p.add_argument("--out", type=Path, required=True)
    p.add_argument("--label", default=None,
                   help="the command as a finding names it (default: its last two words), e.g. "
                        "'tools/devices/sync_web.py --check' when another copy of the tool ran with --root")
    p.add_argument("cmd", nargs=argparse.REMAINDER)
    p.set_defaults(fn=cmd_wrap)
    p = sub.add_parser("prune")
    p.add_argument("--open", type=Path, required=True)
    p.add_argument("--root", type=Path, default=ROOT)
    p.add_argument("results", type=Path, nargs="+")
    p.set_defaults(fn=cmd_prune)
    p = sub.add_parser("suggest")
    p.add_argument("--routing", type=Path, help="ROUTING.md: fills each entry's owner")
    p.add_argument("--ledger", type=Path, help="LEDGER.md: fills each entry's why (its fix)")
    p.add_argument("--ledger-ref", default="docs/audit/2026-11-12/LEDGER.md", help="ledger path written into the file")
    p.add_argument("--into", type=Path, help="an open.json to update: only the --ids entries change")
    p.add_argument("--ids", help="with --into: the ids (comma-separated) whose entries become the current findings")
    p.add_argument("results", type=Path, nargs="+")
    p.set_defaults(fn=cmd_suggest)
    p = sub.add_parser("score-quotes")
    p.add_argument("--root", type=Path, default=ROOT)
    p.add_argument("--message", type=Path, required=True)
    p.set_defaults(fn=cmd_score_quotes)
    p = sub.add_parser("list")
    p.set_defaults(fn=cmd_list)
    args = ap.parse_args(argv)
    return args.fn(args)


if __name__ == "__main__":
    sys.exit(main())
