"""t2_window.py's cases (run by `t2_window.py --check`): synthetic plans in the recorder's
`--plan-only` form, the rule's inclusive edges, the plan check, the command line, the
registered length against the registered plan, and the function's own sha256 against the one
the registration records. The CLI cases write their plans into a fresh folder under TMPDIR and
leave it there."""

import hashlib
import json
import tempfile
import unittest
from pathlib import Path

import t2_window as w

KILL, MARGIN, LENGTHS, START = 60.0, 8.0, list(range(120, 601, 60)), "03:13"

QUIET = "\n".join(f"apt-{n} (seed 80{n}1, {'' if n % 2 else 'no '}walking aid): 03:13:00 Bed" for n in range(1, 9)) + "\n"


def plan(*extra: str) -> str:
    """The quiet plan, with apt-7's line carrying `extra` arrivals after its 03:13:00 Bed."""
    lines = QUIET.splitlines()
    lines[6] = ", ".join([lines[6], *extra])
    return "\n".join(lines) + "\n"


def length(text: str, start: str = START):
    c = w.window_length(w.arrivals(text, start), LENGTHS, KILL, MARGIN)
    return c.length_s if c else None


class Rule(unittest.TestCase):
    def test_a_plan_where_120_s_qualifies(self):
        self.assertEqual(length(plan("03:14:40 Bathroom")), 120)  # 100 s

    def test_only_a_later_step_qualifies(self):
        # The stack's plan: apt-7 at the bathroom at 03:15:08, 128 s: 128 > 112 at 120 s, 128 <= 172 at 180 s.
        self.assertEqual(length(plan("03:15:08 Bathroom", "03:21:24 Bed")), 180)
        self.assertEqual(length(plan("03:19:40 Sofa")), 420)  # 400 s

    def test_nothing_qualifies_and_it_stops(self):
        self.assertIsNone(length(QUIET))
        self.assertIsNone(length(plan("03:13:30 Bathroom")))  # 30 s: before the kill tick
        self.assertIsNone(length(plan("03:22:53 Bathroom")))  # 593 s: within 8 s of 600 s

    def test_the_edges_are_inclusive_and_pinned(self):
        q = lambda t, n: w.qualifies(t, n, KILL, MARGIN)
        self.assertTrue(q(68.0, 120))  # exactly 8 s after the kill tick
        self.assertFalse(q(67.5, 120))  # 7.5 s after it
        self.assertFalse(q(67.9, 600))
        self.assertTrue(q(112.0, 120))  # exactly 8 s before the end
        self.assertFalse(q(112.5, 120))  # 7.5 s before it
        self.assertTrue(q(592.0, 600))
        self.assertFalse(q(592.1, 600))
        # The same edges as printed (whole seconds).
        self.assertEqual(length(plan("03:14:08 Bathroom")), 120)  # 68 s
        self.assertIsNone(length(plan("03:14:07 Bathroom")))  # 67 s: no length can take it
        self.assertEqual(length(plan("03:14:52 Bathroom")), 120)  # 112 s
        self.assertEqual(length(plan("03:14:53 Bathroom")), 180)  # 113 s
        self.assertEqual(length(plan("03:22:52 Bathroom")), 600)  # 592 s

    def test_the_earliest_qualifying_arrival_is_named(self):
        c = w.window_length(w.arrivals(plan("03:15:08 Bathroom", "03:15:30 Basin"), START), LENGTHS, KILL, MARGIN)
        self.assertEqual((c.length_s, c.arrival.apartment, c.arrival.t, c.arrival.place), (180, "apt-7", 128.0, "Bathroom"))

    def test_days_join_at_midnight(self):
        self.assertEqual(length("apt-1 (seed 1, no walking aid): 23:59:00 Bed, 00:01:08 Bathroom\n", "23:59"), 180)


class Reading(unittest.TestCase):
    def test_only_plan_lines_are_read(self):
        for bad in [QUIET + "exit 0\n", QUIET + QUIET.splitlines()[0] + "\n", "", "apt-1 (seed 1, walking aid): Bed\n"]:
            with self.assertRaises(w.PlanError, msg=bad[-40:]):
                w.arrivals(bad, START)


class PlanCheck(unittest.TestCase):
    long = plan("03:15:08 Bathroom", "03:21:24 Bed")

    def test_it_holds_when_the_short_plan_is_the_long_one_cut_at_its_end(self):
        self.assertEqual(w.plan_check(QUIET, self.long, START, 120), [])
        self.assertEqual(w.plan_check(plan("03:15:08 Bathroom"), self.long, START, 180), [])
        self.assertEqual(w.plan_check(self.long, self.long, START, 600), [])

    def test_it_fails_on_another_arrival_or_another_apartment(self):
        self.assertTrue(w.plan_check(QUIET, self.long, START, 180))  # the short plan lacks 03:15:08
        self.assertTrue(w.plan_check(plan("03:15:09 Bathroom"), self.long, START, 180))
        self.assertTrue(w.plan_check("\n".join(QUIET.splitlines()[:7]) + "\n", QUIET, START, 120))


class CommandLine(unittest.TestCase):
    def files(self, **texts: str) -> dict[str, Path]:
        d = Path(tempfile.mkdtemp(prefix="t2_window-check-"))
        out = {}
        for name, text in texts.items():
            out[name] = d / f"{name}.txt"
            out[name].write_text(text)
        return out

    def test_exit_codes(self):
        f = self.files(stack=plan("03:15:08 Bathroom", "03:21:24 Bed"), quiet=QUIET, bad="exit 0\n", short=plan("03:15:08 Bathroom"))
        self.assertEqual(w.main(["length", str(f["stack"])]), 0)
        self.assertEqual(w.main(["length", str(f["quiet"])]), 1)
        self.assertEqual(w.main(["length", str(f["bad"])]), 2)
        self.assertEqual(w.main(["plan-check", str(f["short"]), str(f["stack"]), "--length", "180"]), 0)
        self.assertEqual(w.main(["plan-check", str(f["quiet"]), str(f["stack"]), "--length", "180"]), 1)


class Registration(unittest.TestCase):
    """The committed registration: its rule reads, its recorded plan is the sha256 it names, the
    function gives that plan the length it registers, and the function is the one it registers."""

    def test_the_function_is_the_registered_one(self):
        want = json.loads(w.REFERENCE.read_text())["windowRule"]["function"]["sha256"]
        got = hashlib.sha256(Path(w.__file__).read_bytes()).hexdigest()
        self.assertEqual(
            got,
            want,
            f"{Path(w.__file__).name} is sha256 {got}, but {w.REFERENCE.name}'s windowRule.function.sha256 is {want}: "
            "an edit to the function needs a new, dated amendment of the registration (its history) that records it",
        )

    def test_the_registered_length_is_the_rules_on_the_registered_plan(self):
        ref = json.loads(w.REFERENCE.read_text())
        r = w.rule()
        self.assertEqual((r.start, r.kill_s, r.margin_s, r.lengths[0], r.lengths[-1]), ("03:13", 60.0, 8.0, 120, 600))
        recorded = ref["windowRule"]["plan"]
        text = "\n".join(recorded["lines"]) + "\n"
        self.assertEqual(hashlib.sha256(text.encode()).hexdigest(), recorded["sha256"])
        self.assertEqual(recorded["args"], ref["planCheck"]["long"])
        c = w.window_length(w.arrivals(text, r.start), r.lengths, r.kill_s, r.margin_s)
        self.assertEqual(c.length_s, r.registered_s)
        self.assertEqual(c.length_s, ref["windowRule"]["derivedS"])
        self.assertEqual(ref["planCheck"]["short"][ref["planCheck"]["short"].index("--routine-window") + 2], str(r.registered_s))


if __name__ == "__main__":
    unittest.main()
