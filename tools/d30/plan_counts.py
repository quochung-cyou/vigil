#!/usr/bin/env python3
"""D-30 rule 3: the minimum contents of a routine window, counted from vigil_wing_record --plan-only, and
the choice of the scored nights A and B (D30-rule-3.txt, sections 2 and 3; rulings c6c4ac7a and 8bdad993).

  plan_counts.py --check
      the self-test, on made-up plan lines and a made-up home file only; it reads no file
  plan_counts.py pins --tree TREE
      the code lines the counting rests on, found or not, in TREE (a checkout at the rule's commit)
  plan_counts.py count --tree TREE --plan FILE
      one plan's counts; FILE is the stdout of one --plan-only run
  plan_counts.py select --tree TREE --bin VIGIL_WING_RECORD --out DIR
      the rule (iii): --plan-only for S_k = 40,000,000 + k, k = 0 to 99, in that order, with A's command
      less its --commit, --force and --out-dir:
        VIGIL_WING_RECORD --date 2026-11-10 --routine-window 02:00 1080 --day 0 --day-seed S_k
          --seed 50017 --detail full --plan-only
      run in TREE/code. It stops after the second seed that meets (i): the first is A's, the second B's.
      B's plan is then printed again with --seed 60017, and its arrivals must equal those printed with
      50017. Writes DIR/plan-S-SEED.txt (each run's stdout) and DIR/plan_counts.txt (the report: every
      checked seed's counts). DIR must not hold a report already.

Exit 0: done (select: A and B chosen). 3 (select): fewer than two of the 100 meet (i), and the step stops.
1: a problem (a pin not found, a malformed plan, a mismatch, a failed run). 2: usage.

What is read from a plan: each line "apt-N (seed S, [no ]walking aid): HH:MM:SS Place, HH:MM:SS Place, ..."
(vigil-wing vigil_wing_record.rs `print_plans`); of it, each entry's clock time and place, and "walking
aid" or "no walking aid". The first entry is where she is at the window start, each next one a planned
arrival. Nothing else is read from a plan.

Fixed facts from the code (each pinned in PINS, checked against TREE before any count):
- The parking habit by apartment (vigil-day residents.rs `roster`): apt-1 and apt-5 InFront, apt-3 and
  apt-7 Bedside, the others no walker. The line's walking-aid mark must agree with it.
- In bed, an InFront walker stands at the grip pose of standUp (1.30, 1.95) facing the edge yaw -pi/2:
  (1.30, 1.55), 0.40 m away (aid.rs `bed_place`, `grip_pose`, GRIP_OFFSET_M 0.4; sim.rs's Follower
  arguments). Its nearest place among parking (2.95, 1.15), bedside (1.85, 1.90) and standUp is standUp:
  a night spot. A Bedside walker stands at aidBedside, its own nearest place: not a night spot, though
  0.552 m from standUp.
- A non-user's walker stands at the spot of the window's start place all window (N-59; sim.rs). Its
  position is not in the plan; it is left out, so c3 is a lower bound.
- Each apartment's night is its resident's commissioned window, nightStart to nightEnd of resident-N in
  TREE/code/crates/vigil-world/demo_home.json (as aid_diag.py inbed reads it, the window R3 uses).

The counts, per plan. Per apartment the entries give intervals: from each entry's time to the next one's
(the last to the window end), at that entry's place; a Bed interval is one at Bed. M = 300 s (a trip's
transfers, at most TRIP_TRANSFERS_MAX_S = 186 s, and a walk of up to 114 s). Times are whole seconds.
- c1: the window's seconds at night, per apartment.
- c2: for a walker user, each arrival away from Bed whose entry before it is at Bed and at least M
  earlier; c2f over the InFront users (beside a walker at the night spot), c2b over the Bedside users.
- c3: over the InFront users, each Bed interval's seconds at night, less M for each of its ends that lies
  strictly inside the window (a return to bed, a get-up), not below 0. c3' (printed only): the same over
  every walker user whose bed place lies within AID_PLACE_NEAR_M of standUp (the ruling's words).
- c4: c3's rule over all 8 apartments; its walker users' part is printed too.
(i), the minimums: c1 = 1080 s in every apartment; c2f >= 1; c3 >= 540 s; c4 >= 4,320 s.
"""

import hashlib
import json
import math
import os
import re
import subprocess
import sys

WINDOW_CLOCK = "02:00"
WINDOW_START_S = 2 * 3600
WINDOW_S = 1080
DATE = "2026-11-10"
DAY = 0
SEED_A = 50017
SEED_B = 60017
CANDIDATES = [40_000_000 + k for k in range(100)]
M_S = 300
MIN_C1_S = WINDOW_S
MIN_C2F = 1
MIN_C3_S = 540
MIN_C4_S = 4320
APARTMENTS = list(range(1, 9))
HOME_FILE = "code/crates/vigil-world/demo_home.json"

# vigil-day residents.rs `roster`, in apartment order (pinned below).
HABIT = {1: "InFront", 2: None, 3: "Bedside", 4: None, 5: "InFront", 6: None, 7: "Bedside", 8: None}
PLACES = ["Bed", "Bathroom", "Basin", "Armchair", "Sofa", "DiningChair", "RobotDock"]

# The room's places, room frame (pinned below).
STAND_UP = (1.3, 1.95)
AID_BEDSIDE = (1.85, 1.9)
PARKING = (2.95, 1.15)
GRIP_OFFSET_M = 0.4
EDGE_YAW = -math.pi / 2
AID_PLACE_NEAR_M = 0.6
TRIP_TRANSFERS_MAX_S = 30 + 90 + 6 + 60

# Each pin: (path in TREE, the lines that must follow one another there, stripped, and why).
PINS = [
    ("code/crates/vigil-wing/src/bin/vigil_wing_record.rs",
     ['let s = s.rem_euclid(86_400.0) as u32;', 'format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)'],
     "the plan's clock: whole seconds, HH:MM:SS"),
    ("code/crates/vigil-wing/src/bin/vigil_wing_record.rs",
     ['let arrivals: Vec<String> = night.arrivals.iter().map(|(t, place)| format!("{} {place:?}", clock(start as f64 + t))).collect();',
      'println!(', '"apt-{} (seed {}, {}walking aid): {}",', 'i + 1,', 'cfg.apartment_seed(i),',
      'if profile.uses_walking_aid { "" } else { "no " },', 'arrivals.join(", ")'],
     "the plan line's format"),
    ("code/crates/vigil-wing/src/bin/vigil_wing_record.rs",
     ['if a.plan_only {', 'print_plans(&cfg);', 'continue;'],
     "--plan-only prints the plans and simulates nothing"),
    ("code/crates/vigil-wing/src/routine.rs",
     ['pub fn routine_window(p: &Profile, fp: &FloorPlan, day_seed: u64, first_day: i64, start_clock_s: u32, duration_s: u32) -> RoutineNight {'],
     "the plan takes no sensor seed and no calendar"),
    ("code/crates/vigil-wing/src/routine.rs",
     ['if at <= start {', 'at_start = place;', '} else if at < end && !(t == 0 && k > 0) {', 'arrivals.push((at - start, place));'],
     "the arrivals: the place at the start, then each arrival inside the window"),
    ("code/crates/vigil-wing/src/routine.rs",
     ['arrivals.insert(0, (0.0, at_start));'],
     "the first entry is the start place"),
    ("code/crates/vigil-wing/src/routine.rs",
     ['PersonState::LyingInBed | PersonState::SittingInBed | PersonState::SittingOnBedEdge => {',
      'aid::bed_place(parking, bed.standing_at_bed, self.edge_yaw, bed.aid_bedside, vigil_world::world::aid_bedside_yaw(bed))'],
     "in bed, the walker stands at the habit's bed place"),
    ("code/crates/vigil-wing/src/routine.rs",
     ['bed_yaw: f32,', 'edge_yaw: f32,', 'up_yaw: f32,'],
     "Follower::new's yaw arguments, in order"),
    ("code/crates/vigil-wing/src/sim.rs",
     ['pl.yaw_to_wing(PI),', 'pl.yaw_to_wing(-FRAC_PI_2),', 'pl.yaw_to_wing(0.0),'],
     "the routine window's Follower: the edge yaw is -pi/2 in the room frame"),
    ("code/crates/vigil-wing/src/sim.rs",
     ['follower.walker_start().map(|w| pl.pose_to_local(w)).unwrap_or(vigil_nav::Pose2 { x: start[0], y: start[1], yaw: 0.0 }),'],
     "a non-user's walker stands at the start place's spot (N-59)"),
    ("code/crates/vigil-wing/src/aid.rs",
     ['AidParking::InFront => grip_pose(standing, edge_yaw),',
      'AidParking::Bedside => Pose2 { x: bedside[0], y: bedside[1], yaw: bedside_yaw },'],
     "the habit's bed place"),
    ("code/crates/vigil-wing/src/aid.rs",
     ['Pose2 { x: pos[0] + GRIP_OFFSET_M * c, y: pos[1] + GRIP_OFFSET_M * s, yaw }'],
     "the grip pose: GRIP_OFFSET_M ahead"),
    ("code/crates/vigil-world/src/world.rs",
     ['pub const GRIP_OFFSET_M: f32 = 0.4;'],
     "GRIP_OFFSET_M"),
    ("code/crates/vigil-perception/src/lib.rs",
     ['pub const AID_PLACE_NEAR_M: f32 = 0.6;'],
     "AID_PLACE_NEAR_M"),
    ("code/crates/vigil-world/src/apartment.rs",
     ['const WALKER_PARKING: [f32; 2] = [2.95, 1.15];'],
     "the parking place"),
    ("code/crates/vigil-world/src/apartment.rs",
     ['standing_at_bed: [1.3, 1.95],'],
     "standUp"),
    ("code/crates/vigil-world/src/apartment.rs",
     ['walker_start: WALKER_PARKING,', 'aid_bedside: [1.85, 1.9],'],
     "the bedside place"),
    ("code/crates/vigil-world/src/place_bounds.rs",
     ['pub fn aid_places(p: &crate::apartment::Places) -> [[f32; 2]; 2] {', '[p.walker_start, p.aid_bedside]'],
     "the table's places: parking, bedside"),
    ("code/crates/vigil-day/src/residents.rs",
     ['let table = [',
      '(Some(InFront), High, episode_speed, false, true, Open),',
      '(None, Low, 0.60, true, false, Closed),',
      '(Some(Bedside), Medium, 0.40, false, false, Open),',
      '(None, Medium, 0.50, false, false, Ajar),',
      '(Some(InFront), High, 0.30, true, false, Open),',
      '(None, Low, 0.55, false, false, Closed),',
      '(Some(Bedside), Medium, 0.45, true, false, Open),',
      '(None, Low, 0.50, false, false, Ajar),',
      '];'],
     "the roster's parking habits, apt-1 to apt-8"),
    ("code/crates/vigil-day/src/residents.rs",
     ['uses_walking_aid: parking.is_some(),'],
     "the walking-aid mark is the habit's presence"),
    ("code/crates/vigil-day/src/residents.rs",
     ['format!("resident-{}", self.number)'],
     "apt-N's resident is resident-N"),
    ("code/crates/vigil-day/src/places.rs",
     ['pub const ALL: [Place; 7] = [', 'Place::Bed,', 'Place::Bathroom,', 'Place::Basin,', 'Place::Armchair,',
      'Place::Sofa,', 'Place::DiningChair,', 'Place::RobotDock,', '];'],
     "the places a plan names"),
    ("code/crates/vigil-day/src/schedule/night.rs",
     ['const TRIP_TRANSFERS_MAX_S: u32 = 30 + 90 + 6 + 60;'],
     "M covers a trip's transfers"),
    ("code/crates/vigil-day/src/schedule/night.rs",
     ['const TRIP_COUNT_CDF: [(f64, u32); 3] = [(0.2, 0), (0.7, 1), (1.0, 2)];'],
     "the size estimate's trip counts"),
]

LINE_RE = re.compile(r"^apt-(\d+) \(seed (\d+), (no )?walking aid\): (.+)$")
ENTRY_RE = re.compile(r"^(\d\d):(\d\d):(\d\d) ([A-Za-z]+)$")


class Problem(Exception):
    pass


def dist(a, b):
    return math.hypot(a[0] - b[0], a[1] - b[1])


def bed_place(habit):
    """Where the walker stands while she is in bed (room frame)."""
    if habit == "InFront":
        return (STAND_UP[0] + GRIP_OFFSET_M * math.cos(EDGE_YAW), STAND_UP[1] + GRIP_OFFSET_M * math.sin(EDGE_YAW))
    if habit == "Bedside":
        return AID_BEDSIDE
    return None


def nearest_place(p):
    near = [(dist(p, q), name) for name, q in (("parking", PARKING), ("bedside", AID_BEDSIDE), ("standUp", STAND_UP))]
    d, name = min(near)
    return name if d <= AID_PLACE_NEAR_M else None


def at_night_spot(habit):
    p = bed_place(habit)
    return p is not None and nearest_place(p) == "standUp"


def near_stand_up(habit):
    p = bed_place(habit)
    return p is not None and dist(p, STAND_UP) <= AID_PLACE_NEAR_M


def geometry_facts():
    """The fixed facts the counts rest on; raises Problem if one does not hold."""
    f = bed_place("InFront")
    facts = [
        (abs(f[0] - 1.30) < 1e-9 and abs(f[1] - 1.55) < 1e-9, f"the InFront bed place is (1.30, 1.55): ({f[0]:.3f}, {f[1]:.3f})"),
        (abs(dist(f, STAND_UP) - 0.40) < 1e-9, "the InFront bed place is 0.40 m from standUp"),
        (at_night_spot("InFront"), "the InFront bed place's nearest place is standUp"),
        (not at_night_spot("Bedside"), "the Bedside bed place's nearest place is the bedside"),
        (near_stand_up("Bedside"), "the Bedside bed place is within AID_PLACE_NEAR_M of standUp"),
        (TRIP_TRANSFERS_MAX_S == 186 and M_S - TRIP_TRANSFERS_MAX_S == 114, "M = 186 s of transfers + 114 s"),
    ]
    bad = [why for ok, why in facts if not ok]
    if bad:
        raise Problem("geometry: " + "; ".join(bad))
    return [why for _, why in facts]


def pins(tree):
    """[(path, why, found)] for every pin."""
    out = []
    for path, lines, why in PINS:
        try:
            have = [x.strip() for x in open(os.path.join(tree, path), encoding="utf-8").read().splitlines()]
        except OSError:
            out.append((path, why, False))
            continue
        n = len(lines)
        found = any(have[i:i + n] == lines for i in range(len(have) - n + 1))
        out.append((path, why, found))
    return out


def clock_s(hhmm, what):
    """vigil-nodes msg::clock_s, as aid_diag.py reads it: HH:MM as seconds after midnight."""
    h, sep, m = (hhmm if isinstance(hhmm, str) else "").partition(":")
    if not sep or len(h) != 2 or len(m) != 2 or not (h.isdigit() and m.isdigit()) or int(h) >= 24 or int(m) >= 60:
        raise Problem(f"home file: {what} {hhmm!r} is not a local time HH:MM")
    return int(h) * 3600 + int(m) * 60


def is_night(c, start, end):
    """vigil-care CareConfig::is_night."""
    c = c % 86400
    return start <= c < end if start <= end else (c >= start or c < end)


def home_windows(raw):
    """{apartment: (night start s, night end s)} from the home file's bytes."""
    out = {}
    for r in json.loads(raw)["residents"]:
        t = r["alarmThresholds"]
        out[r["residentId"]] = (clock_s(t["nightStart"], "nightStart"), clock_s(t["nightEnd"], "nightEnd"))
    missing = [a for a in APARTMENTS if f"resident-{a}" not in out]
    if missing:
        raise Problem(f"home file: no window for resident-{', resident-'.join(map(str, missing))}")
    return {a: out[f"resident-{a}"] for a in APARTMENTS}


def parse_plan(text):
    """{apartment: (aid mark, [(seconds from the window start, place)])}; raises Problem."""
    plans = {}
    for line in text.splitlines():
        m = LINE_RE.match(line.strip())
        if not m:
            continue
        apt, uses = int(m.group(1)), m.group(3) is None
        if apt in plans:
            raise Problem(f"apt-{apt}: two plan lines")
        if apt not in HABIT:
            raise Problem(f"apt-{apt}: not an apartment of the roster")
        if uses != (HABIT[apt] is not None):
            raise Problem(f"apt-{apt}: the plan says {'' if uses else 'no '}walking aid, the roster's habit is {HABIT[apt]}")
        entries = []
        for e in m.group(4).split(", "):
            em = ENTRY_RE.match(e)
            if not em or em.group(4) not in PLACES:
                raise Problem(f"apt-{apt}: entry {e!r} is not 'HH:MM:SS Place'")
            t = int(em.group(1)) * 3600 + int(em.group(2)) * 60 + int(em.group(3)) - WINDOW_START_S
            entries.append((t, em.group(4)))
        if entries[0][0] != 0:
            raise Problem(f"apt-{apt}: the first entry is not at the window start {WINDOW_CLOCK}:00")
        for (a, _), (b, _) in zip(entries, entries[1:]):
            if b < a:
                raise Problem(f"apt-{apt}: entries out of order")
        if entries[-1][0] >= WINDOW_S:
            raise Problem(f"apt-{apt}: an entry at or after the window end")
        plans[apt] = (uses, entries)
    missing = [a for a in APARTMENTS if a not in plans]
    if missing:
        raise Problem(f"no plan line for apt-{', apt-'.join(map(str, missing))}")
    return plans


def night_seconds(a, b, window):
    return sum(1 for s in range(a, b) if is_night(WINDOW_START_S + s, *window))


def apt_counts(entries, habit, window):
    """(c1, sit-ups, in-bed night seconds after the margin) of one apartment."""
    c1 = night_seconds(0, WINDOW_S, window)
    ups = 0
    if habit is not None:
        for (t0, p0), (t1, p1) in zip(entries, entries[1:]):
            if p0 == "Bed" and p1 != "Bed" and t1 - t0 >= M_S:
                ups += 1
    bed = 0
    ends = [t for t, _ in entries[1:]] + [WINDOW_S]
    for (t0, p), t1 in zip(entries, ends):
        if p != "Bed":
            continue
        inside = (1 if t0 > 0 else 0) + (1 if t1 < WINDOW_S else 0)
        bed += max(0, night_seconds(t0, t1, window) - M_S * inside)
    return c1, ups, bed


def counts(plans, windows):
    per = {a: apt_counts(plans[a][1], HABIT[a], windows[a]) for a in APARTMENTS}
    c = {
        "c1 min": min(per[a][0] for a in APARTMENTS),
        "c2f": sum(per[a][1] for a in APARTMENTS if HABIT[a] == "InFront"),
        "c2b": sum(per[a][1] for a in APARTMENTS if HABIT[a] == "Bedside"),
        "c3": sum(per[a][2] for a in APARTMENTS if at_night_spot(HABIT[a])),
        "c3'": sum(per[a][2] for a in APARTMENTS if near_stand_up(HABIT[a])),
        "c4": sum(per[a][2] for a in APARTMENTS),
        "c4 walker users": sum(per[a][2] for a in APARTMENTS if HABIT[a] is not None),
    }
    short = []
    if any(per[a][0] < MIN_C1_S for a in APARTMENTS):
        short.append("c1 < 1080 s in " + ", ".join(f"apt-{a}" for a in APARTMENTS if per[a][0] < MIN_C1_S))
    if c["c2f"] < MIN_C2F:
        short.append("c2f < 1")
    if c["c3"] < MIN_C3_S:
        short.append("c3 < 540 s")
    if c["c4"] < MIN_C4_S:
        short.append("c4 < 4,320 s")
    return per, c, short


KEYS = ["c1 min", "c2f", "c2b", "c3", "c3'", "c4", "c4 walker users"]


def counts_line(seed, c, short):
    vals = "  ".join(f"{k} {c[k]}" for k in KEYS)
    return f"day seed {seed}: {vals}  meets (i): {'yes' if not short else 'no (' + '; '.join(short) + ')'}"


def per_lines(per):
    return [f"  apt-{a} ({HABIT[a] or 'no walker'}): c1 {per[a][0]} s, sit-ups {per[a][1]}, in bed at night after M {per[a][2]} s"
            for a in APARTMENTS]


def arrivals(plans):
    return {a: plans[a][1] for a in APARTMENTS}


def choose(plan_of, windows, log):
    """The rule (iii). plan_of(day seed, sensor seed) gives a plan's text. Returns (A, B, report lines)
    or (None, None, lines) if fewer than two of the candidates meet (i); raises Problem."""
    chosen, lines = [], []
    for s in CANDIDATES:
        plans = parse_plan(plan_of(s, SEED_A))
        per, c, short = counts(plans, windows)
        lines.append(counts_line(s, c, short))
        log(lines[-1])
        if not short:
            chosen.append((s, plans, per))
            lines += per_lines(per)
            if len(chosen) == 2:
                break
    checked = sum(1 for x in lines if x.startswith("day seed "))
    lines.append(f"checked {checked} of {len(CANDIDATES)} candidates, in order")
    if len(chosen) < 2:
        lines.append(f"fewer than two meet (i) ({len(chosen)}): the step stops, and nothing ships")
        return None, None, lines
    (a, _, _), (b, b_plans, _) = chosen
    again = parse_plan(plan_of(b, SEED_B))
    if arrivals(again) != arrivals(b_plans):
        raise Problem(f"B's plan (day seed {b}) differs between --seed {SEED_A} and --seed {SEED_B}")
    lines.append(f"B's plan printed again with --seed {SEED_B}: the same arrivals in every apartment")
    lines.append(f"A: day seed {a}, sensor seed {SEED_A}. B: day seed {b}, sensor seed {SEED_B}.")
    return a, b, lines


def command(binary, day_seed, seed):
    return [binary, "--date", DATE, "--routine-window", WINDOW_CLOCK, str(WINDOW_S), "--day", str(DAY),
            "--day-seed", str(day_seed), "--seed", str(seed), "--detail", "full", "--plan-only"]


def sha256(path):
    return hashlib.sha256(open(path, "rb").read()).hexdigest()


def tree_setup(tree):
    missing = [(p, why) for p, why, ok in pins(tree) if not ok]
    if missing:
        raise Problem("pins not found in " + tree + ": " + "; ".join(f"{p} ({why})" for p, why in missing))
    raw = open(os.path.join(tree, HOME_FILE), "rb").read()
    return home_windows(raw), hashlib.sha256(raw).hexdigest()


# ---- the self-test (made-up lines only) ----

def fake_line(apt, entries, seed=50017):
    aid = "" if HABIT[apt] is not None else "no "
    text = ", ".join(f"{(WINDOW_START_S + t) // 3600:02d}:{(WINDOW_START_S + t) // 60 % 60:02d}:{(WINDOW_START_S + t) % 60:02d} {p}" for t, p in entries)
    return f"apt-{apt} (seed {seed + 10 * (apt - 1)}, {aid}walking aid): {text}"


def fake_plan(changes=None, seed=50017):
    changes = changes or {}
    return "\n".join(["some other line"] + [fake_line(a, changes.get(a, [(0, "Bed")]), seed) for a in APARTMENTS])


def self_test():
    night = {a: (21 * 3600, 7 * 3600) for a in APARTMENTS}
    failures = []

    def expect(name, got, want):
        if got != want:
            failures.append(f"{name}: got {got!r}, want {want!r}")

    def raises(name, f):
        try:
            f()
        except Problem:
            return
        failures.append(f"{name}: no problem raised")

    geometry_facts()
    # Everyone in bed all window: no get-up.
    _, c, short = counts(parse_plan(fake_plan()), night)
    expect("all in bed", (c["c1 min"], c["c2f"], c["c2b"], c["c3"], c["c3'"], c["c4"], c["c4 walker users"]),
           (1080, 0, 0, 2160, 4320, 8640, 4320))
    expect("all in bed short", short, ["c2f < 1"])
    # apt-1 up at 02:10, back at 02:14.
    p = fake_plan({1: [(0, "Bed"), (600, "Bathroom"), (840, "Bed")]})
    per, c, short = counts(parse_plan(p), night)
    expect("apt-1 trip per", per[1], (1080, 1, 300))
    expect("apt-1 trip", (c["c2f"], c["c3"], c["c4"]), (1, 1380, 7860))
    expect("apt-1 trip meets", short, [])
    # Up too soon after the start: not a sit-up in the window; the bed interval is under M.
    per, c, _ = counts(parse_plan(fake_plan({1: [(0, "Bed"), (180, "Bathroom")]})), night)
    expect("too soon", (per[1][1], per[1][2], c["c2f"]), (0, 0, 0))
    # Exactly M: counts.
    per, _, _ = counts(parse_plan(fake_plan({5: [(0, "Bed"), (300, "Bathroom")]})), night)
    expect("exactly M", per[5][1:], (1, 0))
    # A Bedside user's get-up is c2b, not c2f; its bed time is in c3' and c4, not c3.
    _, c, short = counts(parse_plan(fake_plan({3: [(0, "Bed"), (700, "Bathroom")]})), night)
    expect("bedside", (c["c2f"], c["c2b"], c["c3"], c["c3'"]), (0, 1, 2160, 2160 + 400 + 1080))
    expect("bedside short", short, ["c2f < 1"])
    # A non-user's get-up is no sit-up beside a parked walker.
    per, c, _ = counts(parse_plan(fake_plan({2: [(0, "Bed"), (700, "Bathroom")]})), night)
    expect("non-user", (per[2][1], c["c2f"], c["c2b"], per[2][2]), (0, 0, 0, 400))
    # Back in bed mid-window, then up again: both ends inside; the get-up counts.
    per, _, _ = counts(parse_plan(fake_plan({5: [(0, "Bathroom"), (300, "Bed"), (720, "Bathroom")]})), night)
    expect("both ends", per[5][1:], (1, 0))
    # Not in bed at all.
    per, c, short = counts(parse_plan(fake_plan({1: [(0, "Armchair")], 5: [(0, "Sofa")]})), night)
    expect("no night spot", (c["c3"], c["c2f"]), (0, 0))
    expect("no night spot short", short, ["c2f < 1", "c3 < 540 s"])
    # A night that ends inside the window: c1 and the bed seconds shrink.
    short_night = dict(night)
    short_night[4] = (21 * 3600, 2 * 3600 + 600)
    per, c, short = counts(parse_plan(fake_plan({1: [(0, "Bed"), (600, "Bathroom")]})), short_night)
    expect("short night", (per[4][0], per[4][2], c["c1 min"]), (600, 600, 600))
    expect("short night short", short, ["c1 < 1080 s in apt-4"])
    # Malformed plans.
    raises("missing apartment", lambda: parse_plan("\n".join(fake_plan().splitlines()[:-1])))
    raises("two lines", lambda: parse_plan(fake_plan() + "\n" + fake_line(3, [(0, "Bed")])))
    raises("late first entry", lambda: parse_plan(fake_plan({2: [(5, "Bed")]})))
    raises("out of order", lambda: parse_plan(fake_plan({2: [(0, "Bed"), (600, "Bathroom"), (500, "Bed")]})))
    raises("at the end", lambda: parse_plan(fake_plan({2: [(0, "Bed"), (1080, "Bathroom")]})))
    raises("unknown place", lambda: parse_plan(fake_plan().replace("apt-6 (seed 50067, no walking aid): 02:00:00 Bed",
                                                                    "apt-6 (seed 50067, no walking aid): 02:00:00 Garden")))
    raises("aid mark", lambda: parse_plan(fake_plan().replace("apt-2 (seed 50027, no walking aid)", "apt-2 (seed 50027, walking aid)")))
    raises("home file", lambda: home_windows(json.dumps({"residents": [{"residentId": "resident-1", "alarmThresholds": {"nightStart": "21:00", "nightEnd": "07:00"}}]})))
    raises("home clock", lambda: clock_s("7:00", "nightEnd"))
    expect("home file read", home_windows(json.dumps({"residents": [{"residentId": f"resident-{a}", "alarmThresholds": {"nightStart": "21:00", "nightEnd": "07:00"}} for a in APARTMENTS]}))[8], (75600, 25200))

    # The rule (iii) on made-up plans: candidates 3 and 7 meet (i).
    good = {1: [(0, "Bed"), (600, "Bathroom"), (840, "Bed")]}
    calls = []

    def plan_of(s, seed):
        calls.append((s - CANDIDATES[0], seed))
        return fake_plan(good if s - CANDIDATES[0] in (3, 7) else None, seed)

    a, b, lines = choose(plan_of, night, lambda x: None)
    expect("chosen", (a - CANDIDATES[0], b - CANDIDATES[0]), (3, 7))
    expect("stops after the second", calls, [(k, SEED_A) for k in range(8)] + [(7, SEED_B)])
    expect("every checked seed reported", sum(1 for x in lines if x.startswith("day seed ")), 8)
    # B's re-print differs: a problem.

    def plan_of_differs(s, seed):
        k = s - CANDIDATES[0]
        if k == 7 and seed == SEED_B:
            return fake_plan({1: [(0, "Bed"), (601, "Bathroom"), (840, "Bed")]}, seed)
        return fake_plan(good if k in (3, 7) else None, seed)

    raises("B differs", lambda: choose(plan_of_differs, night, lambda x: None))
    # Fewer than two: stop.
    a, b, lines = choose(lambda s, seed: fake_plan(good if s == CANDIDATES[50] else None, seed), night, lambda x: None)
    expect("fewer than two", (a, b, lines[-1].startswith("fewer than two meet (i) (1)")), (None, None, True))
    expect("all 100 reported", sum(1 for x in lines if x.startswith("day seed ")), 100)
    # The command (A's, less --commit, --force and --out-dir).
    expect("command", command("BIN", 40_000_005, SEED_A),
           ["BIN", "--date", "2026-11-10", "--routine-window", "02:00", "1080", "--day", "0", "--day-seed", "40000005",
            "--seed", "50017", "--detail", "full", "--plan-only"])
    expect("candidates", (len(CANDIDATES), CANDIDATES[0], CANDIDATES[-1]), (100, 40_000_000, 40_000_099))
    # Pins: a made-up tree is not read here; the pin matcher on lines.
    return failures


def main(argv):
    if argv == ["--check"]:
        failures = self_test()
        for f in failures:
            print("FAIL", f)
        print(f"plan_counts --check: {'ok' if not failures else str(len(failures)) + ' failure(s)'}")
        return 0 if not failures else 1
    if len(argv) < 1 or argv[0] not in ("pins", "count", "select"):
        print(__doc__)
        return 2
    opts, i = {}, 1
    while i < len(argv):
        if argv[i] not in ("--tree", "--plan", "--bin", "--out") or i + 1 >= len(argv):
            print(__doc__)
            return 2
        opts[argv[i]] = argv[i + 1]
        i += 2
    need = {"pins": ["--tree"], "count": ["--tree", "--plan"], "select": ["--tree", "--bin", "--out"]}[argv[0]]
    if sorted(opts) != sorted(need):
        print(__doc__)
        return 2
    tree = os.path.abspath(opts["--tree"])
    try:
        print("geometry: " + "; ".join(geometry_facts()))
        if argv[0] == "pins":
            res = pins(tree)
            for p, why, ok in res:
                print(f"{'found' if ok else 'NOT FOUND'}: {p}: {why}")
            print(f"PINS: {'ALL FOUND' if all(ok for _, _, ok in res) else 'NOT ALL FOUND'} ({sum(ok for _, _, ok in res)} of {len(res)})")
            return 0 if all(ok for _, _, ok in res) else 1
        windows, home_sha = tree_setup(tree)
        print(f"PINS: ALL FOUND ({len(PINS)}); home file {HOME_FILE} sha256 {home_sha}")
        if argv[0] == "count":
            plans = parse_plan(open(opts["--plan"], encoding="utf-8").read())
            per, c, short = counts(plans, windows)
            print(f"plan {opts['--plan']} (sha256 {sha256(opts['--plan'])})")
            print(counts_line("(this plan)", c, short))
            print("\n".join(per_lines(per)))
            return 0
        out = os.path.abspath(opts["--out"])
        os.makedirs(out, exist_ok=True)
        report = os.path.join(out, "plan_counts.txt")
        if os.path.exists(report):
            raise Problem(f"{report} exists: a selection runs once")
        binary = os.path.abspath(opts["--bin"])
        head = [f"plan_counts.py select (sha256 {sha256(os.path.abspath(__file__))})",
                f"binary {binary} (sha256 {sha256(binary)})", f"tree {tree}", f"home file sha256 {home_sha}",
                "command: " + " ".join(command(binary, "S", SEED_A)), f"run in {os.path.join(tree, 'code')}"]
        for x in head:
            print(x)

        def plan_of(s, seed):
            r = subprocess.run(command(binary, s, seed), cwd=os.path.join(tree, "code"), capture_output=True, text=True, timeout=900)
            path = os.path.join(out, f"plan-{s}-{seed}.txt")
            with open(path, "w", encoding="utf-8") as f:
                f.write(r.stdout)
            if r.returncode != 0:
                raise Problem(f"day seed {s}, seed {seed}: exit {r.returncode}: {r.stderr.strip()[-400:]}")
            return r.stdout

        a, b, lines = choose(plan_of, windows, print)
        with open(report, "w", encoding="utf-8") as f:
            f.write("\n".join(head + lines) + "\n")
        for x in lines[-3:]:
            print(x)
        print(f"report: {report} (sha256 {sha256(report)})")
        return 0 if a is not None else 3
    except Problem as e:
        print(f"problem: {e}")
        return 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
