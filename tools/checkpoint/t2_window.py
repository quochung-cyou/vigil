#!/usr/bin/env python3
"""T2's window by rule (tools/checkpoint/t2_reference.json, `windowRule` and `planCheck`; rows
B47 and A1b: kill_resume.py imports `window_length` and `plan_check`). Stdlib only.

  python3 -I tools/checkpoint/t2_window.py length LONG_PLAN [--reference FILE]
      the window's length by the rule: the smallest of the rule's lengths (120, 180, ..., 600 s)
      at which some apartment's arrival in LONG_PLAN (the 600 s plan: `vigil_wing_record ...
      --plan-only`'s stdout, read as printed) lies at least the margin after the kill tick and
      at least the margin before the window's end. Exit 0 with the length (and the registered
      one beside it), 1 if no length qualifies (T2 stops), 2 on an unreadable plan or usage
  python3 -I tools/checkpoint/t2_window.py plan-check SHORT_PLAN LONG_PLAN [--length S] [--reference FILE]
      the planCheck: every apartment's line in SHORT_PLAN (the chosen length's plan) equals its
      line in LONG_PLAN without the arrivals at or after the window's end (S, default the
      registered length). Exit 0, 1 (T2 stops; both lines printed) or 2
  python3 -I tools/checkpoint/t2_window.py --check
      self-test (test_t2_window.py): synthetic plans, the inclusive edges, the plan check, and
      the registered length against the registered plan

--plan-only simulates nothing: it prints each apartment's schedule, an input of the run, so a
length set from it is not chosen after a run is seen. A plan line is
`apt-N (seed S, [no ]walking aid): HH:MM:SS Place, HH:MM:SS Place, ...`: where the resident is at
the window's start, then each planned arrival, in whole seconds (the recorder prints the clock
truncated). It gives arrivals, not departures.
"""

import argparse
import json
import re
import sys
import unittest
from dataclasses import dataclass
from pathlib import Path

HERE = Path(__file__).resolve().parent
REFERENCE = HERE / "t2_reference.json"
LINE = re.compile(r"^(apt-\d+) \(seed (\d+), (?:no )?walking aid\): (.+)$")
CLOCK = re.compile(r"(\d{2}):(\d{2}):(\d{2}) ")


class PlanError(Exception):
    """A plan text this reader cannot read (exit 2)."""


@dataclass(frozen=True)
class Arrival:
    apartment: str
    t: float
    clock: str
    place: str


@dataclass(frozen=True)
class Choice:
    length_s: int
    arrival: Arrival


def clock_s(hh_mm_ss: str) -> int:
    parts = [int(p) for p in hh_mm_ss.split(":")]
    if len(parts) == 2:
        parts.append(0)
    if len(parts) != 3 or not (0 <= parts[0] < 24 and 0 <= parts[1] < 60 and 0 <= parts[2] < 60):
        raise PlanError(f"not a clock time: {hh_mm_ss}")
    return parts[0] * 3600 + parts[1] * 60 + parts[2]


def plan_lines(text: str) -> dict[str, str]:
    """Each apartment's line, by apartment. Every non-empty line must be a plan line."""
    lines = {}
    for line in text.splitlines():
        if not line.strip():
            continue
        m = LINE.match(line)
        if not m:
            raise PlanError(f"not a plan line: {line!r}")
        if m.group(1) in lines:
            raise PlanError(f"{m.group(1)} twice")
        lines[m.group(1)] = line
    if not lines:
        raise PlanError("no plan line")
    return lines


def arrivals(text: str, start: str) -> list[Arrival]:
    """Every arrival of every apartment, t in seconds after `start` (HH:MM; days join at midnight)."""
    t0 = clock_s(start)
    out = []
    for apt, line in plan_lines(text).items():
        rest = LINE.match(line).group(3) + ", "
        stamps = list(CLOCK.finditer(rest))
        if not stamps or stamps[0].start() != 0:
            raise PlanError(f"{apt}: no arrival list: {line!r}")
        for k, m in enumerate(stamps):
            end = stamps[k + 1].start() if k + 1 < len(stamps) else len(rest)
            place = rest[m.end():end].removesuffix(", ").strip()
            if not place:
                raise PlanError(f"{apt}: an arrival with no place: {line!r}")
            t = (clock_s(m.group(0).strip()) - t0) % 86400
            out.append(Arrival(apt, float(t), m.group(0).strip(), place))
    return out


def qualifies(t: float, length_s: int, kill_s: float, margin_s: float) -> bool:
    """The rule's test of one arrival: kill + margin <= t <= length - margin (both inclusive)."""
    return kill_s + margin_s <= t <= length_s - margin_s


def window_length(found: list[Arrival], lengths: list[int], kill_s: float, margin_s: float) -> Choice | None:
    """The smallest of `lengths` with an arrival that `qualifies`, and the earliest such arrival;
    None: none qualifies (T2 stops)."""
    for length in sorted(lengths):
        ok = sorted((a for a in found if qualifies(a.t, length, kill_s, margin_s)), key=lambda a: (a.t, a.apartment))
        if ok:
            return Choice(length, ok[0])
    return None


def cut(line: str, start: str, end_s: float) -> str:
    """A plan line without its arrivals at or after `end_s` (seconds after `start`)."""
    t0 = clock_s(start)
    head, rest = line.split(": ", 1)
    kept = [a for a in re.split(r", (?=\d{2}:\d{2}:\d{2} )", rest) if (clock_s(a[:8]) - t0) % 86400 < end_s]
    return f"{head}: {', '.join(kept)}"


def plan_check(short: str, long: str, start: str, length_s: float) -> list[str]:
    """The planCheck's problems (empty: it holds): the apartments differ, or one's short line is
    not its long line cut at the window's end."""
    s, lo = plan_lines(short), plan_lines(long)
    problems = []
    if s.keys() != lo.keys():
        problems.append(f"other apartments: short {sorted(s)}, long {sorted(lo)}")
    for apt in sorted(s.keys() & lo.keys()):
        want = cut(lo[apt], start, length_s)
        if s[apt] != want:
            problems.append(f"{apt}: short {s[apt]!r}; long without arrivals at or after {length_s:g} s {want!r}")
    return problems


@dataclass(frozen=True)
class Rule:
    start: str
    kill_s: float
    margin_s: float
    lengths: list[int]
    registered_s: int


def rule(reference: Path = REFERENCE) -> Rule:
    """The rule's values, from the registration (one place for each)."""
    ref = json.loads(reference.read_text())
    args = ref["window"]["args"]
    i = args.index("--routine-window")
    w = ref["windowRule"]
    span = w["lengthsS"]
    return Rule(args[i + 1], float(ref["ticks"]["killS"]), float(w["marginS"]),
                list(range(span["from"], span["to"] + 1, span["step"])), int(args[i + 2]))


def self_test() -> int:
    sys.path.insert(0, str(HERE))
    suite = unittest.defaultTestLoader.discover(str(HERE), pattern="test_t2_window.py", top_level_dir=str(HERE))
    ok = unittest.TextTestRunner(verbosity=1).run(suite).wasSuccessful()
    print("check: OK" if ok else "check: FAILED")
    return 0 if ok else 1


def main(argv: list[str] | None = None) -> int:
    argv = sys.argv[1:] if argv is None else argv
    if argv == ["--check"]:
        return self_test()
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    length = sub.add_parser("length", help="the window's length by the rule")
    length.add_argument("long", type=Path, help="the 600 s plan (--plan-only's stdout)")
    check = sub.add_parser("plan-check", help="the chosen length's plan against the 600 s plan")
    check.add_argument("short", type=Path)
    check.add_argument("long", type=Path)
    check.add_argument("--length", type=float, help="the window's length, s (default: the registered one)")
    for p in (length, check):
        p.add_argument("--reference", type=Path, default=REFERENCE)
    args = ap.parse_args(argv)
    try:
        r = rule(args.reference)
        if args.cmd == "length":
            choice = window_length(arrivals(args.long.read_text(), r.start), r.lengths, r.kill_s, r.margin_s)
            if choice is None:
                print(f"t2 window: no length of {r.lengths[0]}-{r.lengths[-1]} s has an arrival at least "
                      f"{r.margin_s:g} s after the kill tick ({r.kill_s:g} s) and {r.margin_s:g} s before its end: "
                      "T2 stops (no widening, no other start)", file=sys.stderr)
                return 1
            a = choice.arrival
            print(f"t2 window: {choice.length_s} s from {r.start} ({a.apartment}'s arrival at {a.t:g} s, {a.clock} "
                  f"{a.place}, in [{r.kill_s + r.margin_s:g}, {choice.length_s - r.margin_s:g}] s); "
                  f"registered: {r.registered_s} s")
            print(choice.length_s)
            return 0
        n = args.length if args.length is not None else r.registered_s
        problems = plan_check(args.short.read_text(), args.long.read_text(), r.start, n)
        for p in problems:
            print(f"t2 plan check: {p}", file=sys.stderr)
        print(f"t2 plan check ({n:g} s against the long plan): " + ("FAILED: T2 stops" if problems else "holds"))
        return 1 if problems else 0
    except (PlanError, OSError, KeyError, ValueError) as e:
        print(f"t2 window: ERROR: {e}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
