#!/usr/bin/env python3
"""D-30's diagnosis (report only): the care rule's in-reach decisions, and R5's differing frames,
against the recorded world.

  aid_diag.py decisions --dec DEC.txt --perc PERC.json --rec REC.json --table TABLE.json
                        [--reach M] [--stand X Y] [--cite TEXT] [--out FILE]
  aid_diag.py truth --rec REC.json --run NAME=PERC.json [--run NAME=PERC.json ...] --times T [T ...]
                    [--cite TEXT] [--out FILE]
  aid_diag.py misses --dec DEC.txt --perc PERC.json --rec REC.json --table TABLE.json
                     [--reach M] [--stand X Y] [--cite TEXT] [--out FILE]
  aid_diag.py at --perc PERC.json --rec REC.json --times T [T ...] [--table TABLE.json]
                 [--reach M] [--stand X Y] [--cite TEXT] [--out FILE]
  aid_diag.py inbed --dec DEC.txt --home HOME.json --pair PERC.json REC.json [--pair ...] [--reach M]
                    [--stand X Y] [--cite TEXT] [--out FILE]
  aid_diag.py r5 --pair BASE.json CAND.json REC.json [--pair ...] [--cite TEXT] [--out FILE]
  aid_diag.py --self-test

`inbed` and `r5` are D-30's rule 2's (D30-data-step-rule-2.txt, sha256 423613b9...): its R3 and
its R5, counted. `decisions`, `truth`, `misses` and `at` are the diagnosis's, unchanged.

`decisions` takes every line of DEC.txt (`vigil_robot_stream --aid-decisions`, its per-decision
lines "  PATH t T s: truly X m; perceived ...") whose PATH is PERC.json and whose true distance is
within reach (the scorer's in-reach side: truly <= --reach, default 1.0 m, vigil-care
DEFAULT_AID_REACH_M). For each it takes the perception frame the scorer took (nearest in t) and the
recording frame nearest that frame's t (vigil_optics::frame_at), and gives:
- the walker estimate, or none;
- the bound's source, told by its value: equal to a row of TABLE.json (the place-bounds table the
  run was provisioned with: parking, bedside, elsewhere), else below the elsewhere row (the walker
  fit, which `WalkerEstimator::Auto` takes only when its bound is the smaller; or a held one), else
  above it (`covering_bounds`: several walker regions in the frame);
- the place the estimate lies at by the table's rule (a place row's raw estimate is its reported
  one plus the row's correction; the table's place is the one within 0.6 m of the raw estimate);
- the true walker (the recording's object "walker"), the true error (estimate against it) and
  whether the stated bound covers it;
- d, the estimate's distance from the standing point, and the care rule's sum
  (vigil_care::rules::aid_may_be_out_of_reach: d + max(bound, 0) > reach);
- the term that alerts: "distance" (d > reach on its own), "bound" (d <= reach < d + bound), or
  none (no estimate, or d + bound <= reach).
Each line's recomputed true and perceived distances are checked against the scorer's printed
ones (to its 2 decimals) and the alert count against the file's own summary line; any mismatch is
printed and the exit is 1.
Prints the decisions, then the same collapsed into runs of consecutive decisions that agree (to
the printed decimals), then the counts by cause with their fraction of the false alerts.

`truth` gives, at each time T, the recording frame nearest T: the resident's true position,
posture, true state and body clips, the walker's true position, its true distance from her and
whether it moved since the frame before (the recording's way of showing it pushed). Then, for each
run NAME, its perception frame nearest T: the resident's perceived position and withAid, the
perceived walker and its distance from her, and the resident's state and confidence, with whether
withAid matches the truth (her true state WalkingWithAid) and whether the state matches it.

`misses` takes the other side of DEC.txt: every decision of PERC.json whose true distance is beyond
reach, the perception and recording frames taken as `decisions` takes them, and keeps those where
the rule does not alert (the scorer's misses: no estimate is no alert, as in vigil-care
`alerts_for`, which raises nothing without a distance). For each it gives the apartment and t; the
true walker, its true distance from the standing point, the room it is in (the recording's layout)
and whether it moved since the recording frame before; what the frame holds for the walker (none, a
box without a position, an estimate); the stated bound, its source as `decisions` tells it, and
whether the estimate and bound equal the perception frame before's (a hold may give that; the hold
keeps only bounds <= 0.15 m, vigil-perception WALKER_HOLD_BOUND_M); the true error and whether the
bound covers it; d and d + bound; the cause; and her: true state, posture, clips, perceived state,
whether she is in bed (true state LyingInBed or SittingInBed, the `from` of `alerts_for`'s sit-up
arm), whether it is night (vigil-care CareConfig::is_night at the recording's startClockS + t,
the defaults 21:00-07:00), whether she uses a walking aid (the recording's residents), and the
nearest true sit-up (her true state turning to SittingOnBedEdge from in bed).
The cause is "no estimate", or, with an estimate, "bound short of the true error": a miss with an
estimate has d + bound <= reach < truly, so the true error is at least truly - d > bound (the
triangle inequality); the bound never covers the error there, and the estimate always lies in reach.
A covered error never misses. The tool checks this on each miss, and the counts against the file's
summary line ("out of reach N (misses M)" of the stated bound); a mismatch prints and exits 1.

`at` gives the decision the rule would make at a care tick at each time T on PERC.json: the last
perception frame at or before T (the tick holds the last camera frame's distance and bound,
vigil-world World::care_tick, run after the tick's camera frame), the truth at the
recording frame nearest T, the same fields as `misses`, whether the alert would be true or false
(the true distance against the reach), and the recording's own AidOutOfReach events at T (within
0.05 s), whose text ("Walking aid D m (± B m) from the bed",
vigil-care rules) is checked against the recomputed d and bound to its one decimal; a mismatch, or
an event the recomputed rule does not raise, prints and exits 1. Without --table the bound's source
is not classified.

`inbed` counts rule 2's R3. It takes every decision line of DEC.txt (`vigil_robot_stream
--aid-decisions --every 1 --settle 10`) whose PATH is a pair's PERC.json. The perception frame and
the recording frame are taken as `misses` takes them: the perception frame nearest the decision's
t, and the recording frame nearest that frame's t. Each decision is in reach when its recomputed
true distance is within --reach, and it alerts when d + max(bound, 0) > reach. A decision without
an estimate does not alert. The decision is kept when her true state at the recording frame is
LyingInBed or SittingInBed (vigil-care `alerts_for`'s sit-up arm's `from`) and it is night there
(vigil-care CareConfig::is_night at the recording's startClockS + t). The night window is the
product's own: the one the apartment's room node runs, its resident's commissioned care plan (the
ruling D30-rule-2-data-step-ruling.txt, sha256 a89e1714..., point 1). The decision log records no
night window: the tool checks that no line of DEC.txt names one, and stops if one does. The window is
read from HOME.json (vigil-world demo_home.json, the file every simulated room node is provisioned
from): the alarm thresholds' nightStart and nightEnd of the resident the recording lists, parsed as
vigil-nodes CarePlanMsg::commissioned parses them (HH:MM). A recording that lists no resident or
several, or a resident HOME.json does not hold, is a problem. It prints, per pair with its window and
pooled over the pairs, the kept decisions in reach with their false alerts, and those out of reach
with their misses. Each pair's counts over all its decisions are checked against the
file's summary line for it ("stated bound: within reach N (false alerts A), out of reach M (misses
B)"), and each line's printed distances against the recomputed ones. Any mismatch prints and exits 1.

`r5` counts rule 2's R5 on each pair of runs over the same frames, BASE and CAND, against REC:
- (a) Every field of every frame is compared, with these left out: `walker`, `residentState`,
  `residentConfidence`, and the resident's own `withAid` (the person whose role is Resident).
  Everything else must be identical: the header, the frame count, the frames' t, every other field,
  and every other person's fields. Each frame that differs is listed with its fields.
- (b) The frames where the resident's `withAid` or `residentState` differ. On each, both runs are
  judged against the truth at the recording frame nearest the frame's t:
  - `withAid` is right when it equals her true state being WalkingWithAid (the walker held or
    pushed), as `truth` judges it;
  - the state is right when it equals her true state.
  For each field it prints how many of these frames each run is wrong on. It holds when CAND is
  wrong on no more frames than BASE, pooled over the pairs (the night's apartments). It also prints
  each field counted only on the frames where that field differs, as the diagnosis counted them.
  The verdict is the same: where a field is equal, both runs are right on it or both are wrong.
- `residentConfidence`: the frames where it differs are counted and reported only.
- The exit is 0 when (a) and both fields of (b) hold, and 1 otherwise.
"""
import hashlib
import json
import math
import os
import re
import sys
import tempfile

LINE = re.compile(r"^\s+(\S+) t ([0-9.]+) s: truly ([0-9.]+) m; perceived (.*)$")
EST = re.compile(r"^([0-9.]+) m (?:± ([0-9.]+) m|no bound)$")
SUMMARY = re.compile(r"stated bound: within reach (\d+) \(false alerts (\d+)\)")
STAND = (1.3, 1.95)  # vigil-world apartment::build().places.standing_at_bed
NEAR_M = 0.6  # vigil-perception AID_PLACE_NEAR_M
EQ = 1e-6
MISS_SUMMARY = re.compile(r"stated bound: within reach (\d+) \(false alerts (\d+)\), out of reach (\d+) \(misses (\d+)\)")
AID_TEXT = re.compile(r"^Walking aid ([0-9.]+) m(?: \(± ([0-9.]+) m\))? from the bed$")  # vigil-care rules::alerts_for
NIGHT_START_S, NIGHT_END_S = 21.0 * 3600.0, 7.0 * 3600.0  # vigil-care DEFAULT_NIGHT_START_S, DEFAULT_NIGHT_END_S
IN_BED = ("LyingInBed", "SittingInBed")  # vigil-care alerts_for: the sit-up arm's `from`
HOLD_BOUND_M = 0.15  # vigil-perception WALKER_HOLD_BOUND_M


def dist(a, b):
    return math.hypot(a[0] - b[0], a[1] - b[1])


def nearest(frames, t):
    """The first frame whose t is nearest t (Rust's min_by keeps the first of equals)."""
    best, bd = None, None
    for f in frames:
        d = abs(f["t"] - t)
        if bd is None or d < bd:
            best, bd = f, d
    return best


def table_rows(table):
    """(name, at, correction, bound) per row; elsewhere has at and correction None."""
    rows = []
    for p in table["places"]:
        name = "parking" if "parking" in p["name"] else "bedside" if "bedside" in p["name"] else p["name"]
        rows.append((name, p["at"], p["correctionM"], p["boundM"]))
    e = table["elsewhere"]
    rows.append(("elsewhere", None, None, e["boundM"]))
    return rows


def classify_bound(bound, rows):
    """The bound's source, told by its value (see the module text)."""
    if bound is None:
        return "no bound"
    for name, _, _, b in rows:
        if b is not None and abs(bound - b) <= EQ:
            return f"{name} row"
    ew = [b for name, _, _, b in rows if name == "elsewhere"][0]
    return "below elsewhere (fit or held)" if bound < ew else "above elsewhere (covering)"


def place_of(pos, bound_src, rows):
    """The table's place for this estimate: its raw estimate (a place row's correction added back)
    within NEAR_M of the place's `at`, else elsewhere."""
    raw = pos
    for name, at, corr, _ in rows:
        if bound_src == f"{name} row" and corr is not None:
            raw = (pos[0] + corr[0], pos[1] + corr[1])
    best = None
    for name, at, _, _ in rows:
        if at is not None and dist(raw, at) <= NEAR_M and (best is None or dist(raw, at) < best[1]):
            best = (name, dist(raw, at))
    return (best[0] if best else "elsewhere"), raw


def decisions(dec_path, perc_path, rec_path, table_path, reach, stand):
    perc = json.load(open(perc_path))
    rec = json.load(open(rec_path))
    rows = table_rows(json.load(open(table_path)))
    out, problems, summary = [], [], None
    for line in open(dec_path):
        m = LINE.match(line)
        if not m:
            s = SUMMARY.search(line)
            if s and line.startswith(perc_path + ":"):
                summary = (int(s.group(1)), int(s.group(2)))
            continue
        if m.group(1) != perc_path:
            continue
        t, truly, said = float(m.group(2)), float(m.group(3)), m.group(4)
        if truly > reach:
            continue
        f = nearest(perc["frames"], t)
        rf = nearest(rec["frames"], f["t"])
        w = [o for o in rf["objects"] if o["id"] == "walker"][0]["position"]
        true_m = dist(w, stand)
        if f"{true_m:.2f}" != m.group(3):
            problems.append(f"t {t}: true distance {true_m:.4f} m, the scorer printed {m.group(3)}")
        wk = f.get("walker") or {}
        pos, bound = wk.get("position"), wk.get("positionErrorM")
        r = {"t": f["t"], "true": w, "true_m": true_m, "pos": pos, "bound": bound, "bbox": wk.get("bboxPx"), "area": wk.get("areaPx")}
        if pos is None:
            if said != "no estimate":
                problems.append(f"t {t}: no estimate here, the scorer printed '{said}'")
            r.update(src="no estimate", place="-", raw=None, err=None, covered=None, d=None, sum=None, alert=False, term="no estimate")
        else:
            d = dist(pos, stand)
            e = EST.match(said)
            if not e or f"{d:.2f}" != e.group(1):
                problems.append(f"t {t}: perceived {d:.4f} m, the scorer printed '{said}'")
            src = classify_bound(bound, rows)
            place, raw = place_of(pos, src, rows)
            b = max(bound or 0.0, 0.0)
            alert = d + b > reach
            if abs(d + b - reach) < 1e-4:
                problems.append(f"t {t}: d + bound = {d + b:.6f} m is within 1e-4 of the reach (f32 may decide otherwise)")
            term = ("distance" if d > reach else "bound") if alert else "none"
            err = dist(pos, w)
            r.update(src=src, place=place, raw=raw, err=err, covered=(bound is not None and err <= bound), d=d, sum=d + b, alert=alert, term=term)
        out.append(r)
    alerts = sum(r["alert"] for r in out)
    if summary is None:
        problems.append("no summary line for this file")
    elif summary != (len(out), alerts):
        problems.append(f"the scorer's summary says {summary[0]} in reach, {summary[1]} false alerts; recomputed {len(out)}, {alerts}")
    return out, problems


def f2(x, n=2):
    return "-" if x is None else f"{x:.{n}f}"


def p2(p):
    return "-" if p is None else f"({p[0]:.3f}, {p[1]:.3f})"


def row_text(r):
    return (f"{r['src']} | at {r['place']} | est {p2(r['pos'])} ± {f2(r['bound'], 3)} | true {p2(r['true'])} | "
            f"true error {f2(r['err'], 3)} {'' if r['covered'] is None else 'covered' if r['covered'] else 'NOT covered'} | "
            f"truly {f2(r['true_m'])} | d {f2(r['d'], 3)} | d+bound {f2(r['sum'], 3)} | "
            f"{'ALERT' if r['alert'] else 'no alert'} ({r['term']})")


def runs(out):
    """Consecutive decisions whose text agrees (to the printed decimals), as (t0, t1, n, text)."""
    res = []
    for r in out:
        txt = row_text(r)
        if res and res[-1][3] == txt:
            res[-1][1], res[-1][2] = r["t"], res[-1][2] + 1
        else:
            res.append([r["t"], r["t"], 1, txt])
    return res


def report_decisions(out, problems, reach, head):
    lines = list(head)
    n, alerts = len(out), sum(r["alert"] for r in out)
    lines.append(f"in reach (truly <= {reach} m): {n} decisions, {alerts} false alerts")
    lines.append("")
    lines.append("runs of consecutive decisions that agree (t from-to, how many):")
    for t0, t1, k, txt in runs(out):
        lines.append(f"  t {t0:.1f}-{t1:.1f} s ({k}): {txt}")
    lines.append("")
    lines.append("by cause (bound source, place, term): decisions, false alerts, share of the false alerts")
    groups = {}
    for r in out:
        g = groups.setdefault((r["src"], r["place"], r["term"]), [0, 0, 0, 0])
        g[0] += 1
        g[1] += r["alert"]
        g[2] += bool(r["covered"])
        g[3] += r["covered"] is not None
    for key, (k, a, cov, has) in sorted(groups.items(), key=lambda kv: -kv[1][1]):
        share = f"{100.0 * a / alerts:.1f} %" if alerts else "-"
        cv = f", true error covered in {cov} of {has}" if has else ""
        lines.append(f"  {key[0]} | at {key[1]} | term {key[2]}: {k} decisions, {a} false alerts ({share}){cv}")
    errs = sorted(r["err"] for r in out if r["err"] is not None)
    if errs:
        lines.append(f"true error of the estimates: min {errs[0]:.3f}, median {errs[len(errs) // 2]:.3f}, max {errs[-1]:.3f} m")
    lines.append("")
    lines.append("every decision:")
    for r in out:
        lines.append(f"  t {r['t']:.1f} s: {row_text(r)} | box {r['bbox']} area {r['area']}")
    lines.append("")
    lines.append(f"checks: {len(problems)} problems" + ("" if not problems else ":"))
    lines.extend(f"  {p}" for p in problems)
    return lines


def resident(people, key="role"):
    rs = [p for p in people if p.get(key) == "Resident"]
    return rs[0] if rs else None


def truth(rec_path, runs_, times):
    rec = json.load(open(rec_path))
    percs = [(name, json.load(open(path))) for name, path in runs_]
    lines = []
    frames = rec["frames"]
    for t in times:
        rf = nearest(frames, t)
        k = frames.index(rf)
        prev = frames[k - 1] if k > 0 else None
        res = resident(rf["people"])
        w = [o for o in rf["objects"] if o["id"] == "walker"][0]
        pw = [o for o in prev["objects"] if o["id"] == "walker"][0] if prev else None
        moved = pw is not None and (pw["position"] != w["position"] or pw["yawRad"] != w["yawRad"])
        clips = ", ".join(f"{l['clip']} {l['weight']:.2f}" for l in res["body"]["layers"])
        wd = dist(res["position"], w["position"])
        true_aid = res["truthState"] == "WalkingWithAid"
        lines.append(f"t {t:.1f} s (recording t {rf['t']:.2f}): she is at {p2(res['position'])}, posture {res['posture']}, "
                     f"true state {res['truthState']}, clips {clips}; the walker truly at {p2(w['position'])}, "
                     f"{wd:.3f} m from her, {'moved since the frame before' if moved else 'not moved since the frame before'}")
        for name, perc in percs:
            f = nearest(perc["frames"], t)
            pr = resident(f["people"])
            wk = f.get("walker") or {}
            wp = wk.get("position")
            if pr is None:
                lines.append(f"  {name} (t {f['t']:.1f}): no resident perceived; state {f['residentState']} {f['residentConfidence']}")
                continue
            pd = None if wp is None or pr.get("position") is None else dist(pr["position"], wp)
            aid = pr.get("withAid")
            state = f["residentState"]
            lines.append(f"  {name} (t {f['t']:.1f}): her position {p2(pr.get('position'))}, posture {pr.get('posture')}, withAid {aid} "
                         f"({'right' if aid == true_aid else 'WRONG'}); walker {p2(wp)} ± {f2(wk.get('positionErrorM'), 3)} "
                         f"(true error {f2(None if wp is None else dist(wp, w['position']), 3)}), {f2(pd, 3)} m from her; state {state} ({'right' if state == res['truthState'] else 'WRONG'}), "
                         f"confidence {f['residentConfidence']}; boxes: hers {pr.get('bboxPx')}, the walker's {wk.get('bboxPx')} "
                         f"({wk.get('areaPx')} px)")
    return lines


def nearest_index(frames, t):
    """The index of `nearest`'s frame."""
    best, bd = None, None
    for i, f in enumerate(frames):
        d = abs(f["t"] - t)
        if bd is None or d < bd:
            best, bd = i, d
    return best


def is_night(clock_s, start=NIGHT_START_S, end=NIGHT_END_S):
    """vigil-care CareConfig::is_night."""
    c = clock_s % 86400.0
    return start <= c < end if start <= end else (c >= start or c < end)


def clock_s(hhmm, what):
    """vigil-nodes msg::clock_s: a local time HH:MM as seconds after midnight."""
    h, sep, m = (hhmm if isinstance(hhmm, str) else "").partition(":")
    if not sep or len(h) != 2 or len(m) != 2 or not (h.isdigit() and m.isdigit()) or int(h) >= 24 or int(m) >= 60:
        raise ValueError(f"alarm thresholds: {what} {hhmm!r} is not a local time HH:MM")
    return float(int(h) * 3600 + int(m) * 60)


def home_windows(path):
    """(sha256 of HOME.json, {resident id: (night start s, night end s)}): each resident's
    commissioned night window (alarmThresholds nightStart, nightEnd)."""
    raw = open(path, "rb").read()
    out = {}
    for r in json.loads(raw)["residents"]:
        t = r["alarmThresholds"]
        out[r["residentId"]] = (clock_s(t["nightStart"], "nightStart"), clock_s(t["nightEnd"], "nightEnd"))
    return hashlib.sha256(raw).hexdigest(), out


def rec_window(rec, windows):
    """(resident id, (start, end)) of the recording's one resident in `windows`; raises ValueError."""
    ids = [x.get("id") for x in rec.get("residents", [])]
    if len(ids) != 1:
        raise ValueError(f"the recording lists {len(ids)} residents ({', '.join(map(str, ids)) or 'none'}), not one")
    if ids[0] not in windows:
        raise ValueError(f"{ids[0]} has no commissioned plan in the home file")
    return ids[0], windows[ids[0]]


def window_text(w):
    return f"{clock_text(w[0])[:5]}-{clock_text(w[1])[:5]}"


def room_of(p, layout):
    """The id of the layout room whose polygon holds p (ray casting), else "outside the rooms"."""
    for room in (layout or {}).get("rooms", []):
        poly, inside = room["polygon"], False
        for i in range(len(poly)):
            (x1, y1), (x2, y2) = poly[i], poly[i - 1]
            if (y1 > p[1]) != (y2 > p[1]) and p[0] < x1 + (p[1] - y1) * (x2 - x1) / (y2 - y1):
                inside = not inside
        if inside:
            return room["id"]
    return "outside the rooms"


def walker_of(frame):
    return [o for o in frame["objects"] if o["id"] == "walker"][0]


def sit_ups(frames):
    """The recording's true sit-ups: the t where her true state turns to SittingOnBedEdge from in bed."""
    out, prev = [], None
    for f in frames:
        r = resident(f["people"])
        s = r["truthState"] if r else None
        if s == "SittingOnBedEdge" and prev in IN_BED:
            out.append(f["t"])
        prev = s
    return out


def apartment(rec):
    """The recording's apartment id, its layout's name and the bed's position (to show the scene is the one the standing point is of)."""
    meta, lay = rec.get("meta", {}), rec.get("layout", {})
    bed = [x["position"] for x in lay.get("furniture", []) if x.get("id") == "bed"]
    return f"{(meta.get('apartment') or {}).get('id', meta.get('id', '?'))}", f"{lay.get('name', '?')}, bed at {bed[0] if bed else '?'}"


def clock_text(clock_s):
    c = int(round(clock_s)) % 86400
    return f"{c // 3600:02d}:{c // 60 % 60:02d}:{c % 60:02d}"


def held_index(frames, t):
    """The index of the last frame at or before t: the room node's care tick at t holds the last
    camera frame's distance and bound (vigil-world World::care_tick; vigil-wing's tick runs the
    camera frame before the care step)."""
    best = None
    for i, f in enumerate(frames):
        if f["t"] > t + 1e-4:
            break
        best = i
    return best


def decision_row(pf, i, rec, k, rows, reach, stand, at=None, window=(NIGHT_START_S, NIGHT_END_S)):
    """The decision at perception frame pf[i] against recording frame k (see `misses`); `at` is the
    care tick's time when it is not the frame's own (`at`); `window` the night window (start, end)."""
    f, frames = pf[i], rec["frames"]
    rf = frames[k]
    w = walker_of(rf)
    moved = k > 0 and (walker_of(frames[k - 1])["position"] != w["position"] or walker_of(frames[k - 1])["yawRad"] != w["yawRad"])
    wk = f.get("walker") or {}
    pos, bound = wk.get("position"), wk.get("positionErrorM")
    her = resident(rf["people"])
    pr = resident(f.get("people") or [])
    uses = [x.get("usesWalkingAid") for x in rec.get("residents", []) if her and x.get("id") == her.get("id")]
    at = f["t"] if at is None else at
    clock = rec.get("meta", {}).get("startClockS", 0.0) + at
    r = {"t": f["t"], "at": at, "rec_t": rf["t"], "true": w["position"], "true_m": dist(w["position"], stand), "room": room_of(w["position"], rec.get("layout")),
         "moved": moved, "held": "no walker" if not f.get("walker") else "a box without a position" if pos is None else "an estimate",
         "pos": pos, "bound": bound, "bbox": wk.get("bboxPx"), "area": wk.get("areaPx"),
         "her_pos": her["position"] if her else None, "her_walker_m": dist(her["position"], w["position"]) if her else None,
         "her_state": her["truthState"] if her else None, "her_posture": her.get("posture") if her else None,
         "her_clips": ", ".join(f"{l['clip']} {l['weight']:.2f}" for l in her["body"]["layers"]) if her and "body" in her else "-",
         "perceived_state": f.get("residentState"), "perceived_aid": pr.get("withAid") if pr else None,
         "in_bed": bool(her) and her["truthState"] in IN_BED, "clock": clock, "night": is_night(clock, *window),
         "uses_aid": uses[0] if uses else None}
    r["could_sit_up"] = r["in_bed"] and r["night"] and r["uses_aid"] is True
    if pos is None:
        r.update(src="no estimate", place="-", err=None, covered=None, d=None, sum=None, alert=False, same=None)
    else:
        d = dist(pos, stand)
        src = classify_bound(bound, rows) if rows else "not classified (no table)"
        place = place_of(pos, src, rows)[0] if rows else "-"
        b = max(bound or 0.0, 0.0)
        pw = (pf[i - 1].get("walker") if i > 0 else None) or {}
        err = dist(pos, w["position"])
        r.update(src=src, place=place, err=err, covered=bound is not None and err <= bound, d=d, sum=d + b, alert=d + b > reach,
                 same=pw.get("position") == pos and pw.get("positionErrorM") == bound)
    return r


def miss_cause(r):
    return "no estimate" if r["pos"] is None else f"bound short of the true error ({r['src']})"


def decision_text(r):
    yn = lambda x: "-" if x is None else "yes" if x else "no"
    est = "-" if r["pos"] is None else f"{p2(r['pos'])} ± {f2(r['bound'], 3)}"
    return (f"true walker {p2(r['true'])} in {r['room']}, {'moving' if r['moved'] else 'still'}, truly {r['true_m']:.3f} m | "
            f"frame: {r['held']} {est} (box {r['bbox']}, {r['area']} px) | bound source {r['src']}, at {r['place']}, "
            f"same as the frame before {yn(r['same'])} | true error {f2(r['err'], 3)} "
            f"{'' if r['covered'] is None else 'covered' if r['covered'] else 'NOT covered'} | d {f2(r['d'], 3)} | d+bound {f2(r['sum'], 3)} | "
            f"she: at {p2(r['her_pos'])}, {f2(r['her_walker_m'], 3)} m from the true walker, true {r['her_state']} ({r['her_posture']}; {r['her_clips']}), perceived {r['perceived_state']}, withAid {r['perceived_aid']} | "
            f"in bed {yn(r['in_bed'])}, night {yn(r['night'])} (clock {clock_text(r['clock'])}), uses an aid {yn(r['uses_aid'])}: "
            f"could sit up {yn(r['could_sit_up'])}")


def check_line(m, r, reach, problems):
    """The scorer's printed true and perceived distances against the recomputed ones."""
    t, said = m.group(2), m.group(4)
    if f"{r['true_m']:.2f}" != m.group(3):
        problems.append(f"t {t}: true distance {r['true_m']:.4f} m, the scorer printed {m.group(3)}")
    if r["pos"] is None:
        if said != "no estimate":
            problems.append(f"t {t}: no estimate here, the scorer printed '{said}'")
    else:
        e = EST.match(said)
        if not e or f"{r['d']:.2f}" != e.group(1):
            problems.append(f"t {t}: perceived {r['d']:.4f} m, the scorer printed '{said}'")
        if abs(r["sum"] - reach) < 1e-4:
            problems.append(f"t {t}: d + bound = {r['sum']:.6f} m is within 1e-4 of the reach (f32 may decide otherwise)")


def misses(dec_path, perc_path, rec_path, table_path, reach, stand):
    perc = json.load(open(perc_path))
    rec = json.load(open(rec_path))
    rows = table_rows(json.load(open(table_path)))
    pf, rfs = perc["frames"], rec["frames"]
    out, problems, summary, beyond = [], [], None, 0
    for line in open(dec_path):
        m = LINE.match(line)
        if not m:
            s = MISS_SUMMARY.search(line)
            if s and line.startswith(perc_path + ":"):
                summary = (int(s.group(3)), int(s.group(4)))
            continue
        if m.group(1) != perc_path or float(m.group(3)) < reach - 0.006:
            continue
        i = nearest_index(pf, float(m.group(2)))
        r = decision_row(pf, i, rec, nearest_index(rfs, pf[i]["t"]), rows, reach, stand)
        if r["true_m"] <= reach:
            continue
        if abs(r["true_m"] - reach) < 1e-4:
            problems.append(f"t {m.group(2)}: true distance {r['true_m']:.6f} m is within 1e-4 of the reach (f32 may decide otherwise)")
        check_line(m, r, reach, problems)
        beyond += 1
        if r["alert"]:
            continue
        if r["pos"] is not None and not (r["d"] <= reach and r["err"] > (r["bound"] or 0.0)):
            problems.append(f"t {m.group(2)}: a miss with an estimate whose error the bound covers, or d beyond reach: {decision_text(r)}")
        out.append(r)
    if summary is None:
        problems.append("no summary line for this file")
    elif summary != (beyond, len(out)):
        problems.append(f"the scorer's summary says out of reach {summary[0]}, misses {summary[1]}; recomputed {beyond}, {len(out)}")
    return out, beyond, sit_ups(rfs), problems, apartment(rec)


def report_misses(out, beyond, ups, problems, reach, apt, head):
    lines = list(head)
    lines.append(f"out of reach (truly > {reach} m): {beyond} decisions, {len(out)} misses (no alert)")
    lines.append(f"her true sit-ups (true state to SittingOnBedEdge from in bed): {', '.join(f't {u:.1f} s' for u in ups) or 'none'}")
    lines.append("")
    lines.append("every miss:")
    for r in out:
        near = min(ups, key=lambda u: abs(u - r["t"])) if ups else None
        nt = "-" if near is None else f"t {near:.1f} s ({r['t'] - near:+.1f} s)"
        lines.append(f"  {apt} t {r['t']:.1f} s (recording t {r['rec_t']:.2f}): {decision_text(r)} | cause {miss_cause(r)} | nearest true sit-up {nt}")
    lines.append("")
    lines.append("by cause: misses, share of the misses")
    groups = {}
    for r in out:
        groups[miss_cause(r)] = groups.get(miss_cause(r), 0) + 1
    for cause, k in sorted(groups.items(), key=lambda kv: (-kv[1], kv[0])):
        lines.append(f"  {cause}: {k} ({100.0 * k / len(out):.1f} %)")
    lines.append(f"misses where she could sit up (in bed, night, uses an aid): {sum(r['could_sit_up'] for r in out)} of {len(out)}")
    lines.append(f"misses with her true state in bed: {sum(r['in_bed'] for r in out)}; at night: {sum(r['night'] for r in out)}; "
                 f"perceived in bed: {sum(r['perceived_state'] in IN_BED for r in out)}")
    lines.append("")
    lines.append(f"checks: {len(problems)} problems" + ("" if not problems else ":"))
    lines.extend(f"  {p}" for p in problems)
    return lines


def at_times(perc_path, rec_path, table_path, times, reach, stand):
    perc = json.load(open(perc_path))
    rec = json.load(open(rec_path))
    rows = table_rows(json.load(open(table_path))) if table_path else None
    pf, rfs = perc["frames"], rec["frames"]
    out, problems = [], []
    for t in times:
        i = held_index(pf, t)
        if i is None:
            problems.append(f"t {t}: no perception frame at or before it")
            continue
        r = decision_row(pf, i, rec, nearest_index(rfs, t), rows, reach, stand, at=t)
        r["events"] = [e for e in rec.get("events", []) if e.get("kind") == "AidOutOfReach" and abs(e["t"] - t) < 0.05]
        for e in r["events"]:
            m = AID_TEXT.match(e.get("message", ""))
            if not m:
                problems.append(f"t {t}: the event's text '{e.get('message')}' is not the rule's")
            elif r["pos"] is None:
                problems.append(f"t {t}: the recording raised '{e['message']}', the held frame has no estimate")
            else:
                if f"{r['d']:.1f}" != m.group(1):
                    problems.append(f"t {t}: the event says {m.group(1)} m, recomputed d {r['d']:.4f} m")
                b = r["bound"] if r["bound"] is not None and r["bound"] > 0 else None
                if (m.group(2) is None) != (b is None) or (b is not None and f"{b:.1f}" != m.group(2)):
                    problems.append(f"t {t}: the event says ± {m.group(2)} m, the frame's bound is {r['bound']}")
        if r["events"] and not r["alert"]:
            problems.append(f"t {t}: the recording raised AidOutOfReach, the recomputed rule does not alert")
        truly_out = r["true_m"] > reach
        r["verdict"] = (("a TRUE alert" if truly_out else "a FALSE alert") if r["alert"] else
                        ("no alert: a MISS" if truly_out else "no alert: right"))
        out.append(r)
    return out, problems, apartment(rec)


def report_at(out, problems, reach, apt, head):
    lines = list(head)
    for r in out:
        lines.append(f"{apt} t {r['at']:.1f} s (the care tick holds the perception frame of t {r['t']:.2f}; recording t {r['rec_t']:.2f}): {decision_text(r)}")
        lines.append(f"  the rule (d + bound > {reach} m): {'alert' if r['alert'] else 'no alert'}; truly {'beyond' if r['true_m'] > reach else 'within'} reach: {r['verdict']}")
        for e in r["events"]:
            lines.append(f"  the recording's event at t {e['t']}: {e['kind']} {e.get('severity')} '{e.get('message')}' (state {e.get('state')})")
        if not r["events"]:
            lines.append("  the recording has no AidOutOfReach event at this t")
    lines.append("")
    lines.append(f"checks: {len(problems)} problems" + ("" if not problems else ":"))
    lines.extend(f"  {p}" for p in problems)
    return lines


def inbed(dec_path, pairs, reach, stand, windows):
    """Rule 2's R3 (see the module): per pair, (counts, problems, apartment, window). counts is a
    dict of the kept decisions (her true state in bed, at night) and of all the pair's decisions:
    {"bed": [in reach, false alerts, out of reach, misses], "all": [...]}. `windows` is
    home_windows' map; window is (resident id, (start, end)), or None with a problem."""
    want = {p: k for k, (p, _) in enumerate(pairs)}
    loaded = [(json.load(open(p)), json.load(open(r))) for p, r in pairs]
    res = [({"bed": [0, 0, 0, 0], "all": [0, 0, 0, 0]}, [], None) for _ in pairs]
    wins = []
    for k, (p, _) in enumerate(pairs):
        try:
            wins.append(rec_window(loaded[k][1], windows))
        except ValueError as e:
            res[k][1].append(f"{p}: {e}")
            wins.append(None)
    summaries = [None] * len(pairs)
    for n, line in enumerate(open(dec_path), 1):
        text = line
        for p in want:
            text = text.replace(p, "")  # a file's own name is not the log's
        if "night" in text.lower():
            res[0][1].append(f"{dec_path} line {n} names a night: {line.strip()[:120]} (the window is read from the commissioned plans only)")
        m = LINE.match(line)
        if not m:
            s = MISS_SUMMARY.search(line)
            if s and line.split(":")[0] in want:
                summaries[want[line.split(":")[0]]] = tuple(int(s.group(k)) for k in (1, 2, 3, 4))
            continue
        if m.group(1) not in want:
            continue
        k = want[m.group(1)]
        perc, rec = loaded[k]
        counts, problems, _ = res[k]
        if wins[k] is None:
            continue
        pf, rfs = perc["frames"], rec["frames"]
        i = nearest_index(pf, float(m.group(2)))
        r = decision_row(pf, i, rec, nearest_index(rfs, pf[i]["t"]), None, reach, stand, window=wins[k][1])
        check_line(m, r, reach, problems)
        if abs(r["true_m"] - reach) < 1e-4:
            problems.append(f"t {m.group(2)}: true distance {r['true_m']:.6f} m is within 1e-4 of the reach (f32 may decide otherwise)")
        side = [0, 1] if r["true_m"] <= reach else [2, 3]
        for key in ("all", "bed") if r["in_bed"] and r["night"] else ("all",):
            counts[key][side[0]] += 1
            counts[key][side[1]] += 1 if (r["alert"] if side[0] == 0 else not r["alert"]) else 0
    out = []
    for k, (p, r) in enumerate(pairs):
        counts, problems, _ = res[k]
        if wins[k] is None:
            pass
        elif summaries[k] is None:
            problems.append(f"{p}: no summary line in {dec_path}")
        elif summaries[k] != tuple(counts["all"]):
            problems.append(f"{p}: the scorer's summary says within reach {summaries[k][0]} (false alerts {summaries[k][1]}), out of reach "
                            f"{summaries[k][2]} (misses {summaries[k][3]}); recomputed {counts['all']}")
        out.append((counts, problems, apartment(loaded[k][1]), wins[k]))
    return out


def counts_text(c):
    return f"within reach {c[0]} (false alerts {c[1]}), out of reach {c[2]} (misses {c[3]})"


def report_inbed(pairs, res, reach, head):
    lines = list(head)
    pooled, allp, problems = [0, 0, 0, 0], [0, 0, 0, 0], []
    for (p, _), (c, pr, apt, win) in zip(pairs, res):
        wt = f"night {window_text(win[1])} ({win[0]}'s commissioned plan)" if win else "no night window"
        lines.append(f"{apt[0]} {p}: {wt}; in bed at night: {counts_text(c['bed'])}; all decisions: {counts_text(c['all'])}")
        pooled = [a + b for a, b in zip(pooled, c["bed"])]
        allp = [a + b for a, b in zip(allp, c["all"])]
        problems += pr
    lines.append(f"pooled: in bed at night: {counts_text(pooled)}")
    lines.append(f"pooled, all decisions: {counts_text(allp)}")
    lines.append("")
    lines.append(f"checks: {len(problems)} problems" + ("" if not problems else ":"))
    lines.extend(f"  {x}" for x in problems)
    return lines, problems


def r5_strip(frame):
    """A frame without what R5 lets differ: the walker, the resident's state and confidence, and the
    resident's own withAid (every other person's fields stay)."""
    f = {k: v for k, v in frame.items() if k not in ("walker", "residentState", "residentConfidence")}
    if "people" in f:
        f["people"] = [{k: v for k, v in p.items() if not (p.get("role") == "Resident" and k == "withAid")} for p in f["people"]]
    return f


def r5(base_path, cand_path, rec_path):
    """Rule 2's R5 on one pair (see the module): a dict of what it counts."""
    b, c, rec = json.load(open(base_path)), json.load(open(cand_path)), json.load(open(rec_path))
    out = {"frames": len(b.get("frames", [])), "a": [], "differ": 0, "conf": 0,
           "aid": {"differ": 0, "base": 0, "cand": 0, "base_own": 0, "cand_own": 0},
           "state": {"differ": 0, "base": 0, "cand": 0, "base_own": 0, "cand_own": 0}, "lines": []}
    for key in sorted((set(b) | set(c)) - {"frames"}):
        if b.get(key) != c.get(key):
            out["a"].append(f"the header's {key} differs")
    if len(b.get("frames", [])) != len(c.get("frames", [])):
        out["a"].append(f"the frame counts differ: {len(b.get('frames', []))} and {len(c.get('frames', []))}")
        return out
    rfs = rec["frames"]
    for fb, fc in zip(b["frames"], c["frames"]):
        sb, sc = r5_strip(fb), r5_strip(fc)
        if sb != sc:
            keys = sorted(k for k in set(sb) | set(sc) if sb.get(k) != sc.get(k))
            out["a"].append(f"t {fb.get('t')}: {', '.join(keys)} differ")
        if fb.get("residentConfidence") != fc.get("residentConfidence"):
            out["conf"] += 1
        pb, pc = resident(fb.get("people") or []), resident(fc.get("people") or [])
        ab, ac = (pb or {}).get("withAid"), (pc or {}).get("withAid")
        stb, stc = fb.get("residentState"), fc.get("residentState")
        if ab == ac and stb == stc:
            continue
        out["differ"] += 1
        her = resident(nearest(rfs, fb["t"])["people"])
        truth_state = her["truthState"] if her else None
        true_aid = truth_state == "WalkingWithAid"
        wrong = {"aid": (ab != true_aid, ac != true_aid), "state": (stb != truth_state, stc != truth_state)}
        for field, differs in (("aid", ab != ac), ("state", stb != stc)):
            out[field]["differ"] += differs
            out[field]["base"] += wrong[field][0]
            out[field]["cand"] += wrong[field][1]
            out[field]["base_own"] += differs and wrong[field][0]
            out[field]["cand_own"] += differs and wrong[field][1]
        rw = lambda w: "WRONG" if w else "right"
        out["lines"].append(f"t {fb['t']}: true state {truth_state}; withAid BASE {ab} ({rw(wrong['aid'][0])}), CAND {ac} ({rw(wrong['aid'][1])}); "
                            f"state BASE {stb} ({rw(wrong['state'][0])}), CAND {stc} ({rw(wrong['state'][1])})")
    return out


def report_r5(triples, res, head):
    lines = list(head)
    pooled = {"frames": 0, "differ": 0, "conf": 0, "a": 0, "aid": {"differ": 0, "base": 0, "cand": 0, "base_own": 0, "cand_own": 0},
              "state": {"differ": 0, "base": 0, "cand": 0, "base_own": 0, "cand_own": 0}}
    for (bp, cp, _), r in zip(triples, res):
        lines.append(f"{bp} against {cp}: {r['frames']} frames")
        lines.append(f"  (a) {len(r['a'])} frames or header fields differ outside the walker, withAid, the resident's state and confidence")
        lines.extend(f"    {x}" for x in r["a"])
        lines.append(f"  (b) {r['differ']} frames where withAid or the state differ: withAid differs in {r['aid']['differ']}, "
                     f"BASE wrong on {r['aid']['base']}, CAND on {r['aid']['cand']}; the state differs in {r['state']['differ']}, "
                     f"BASE wrong on {r['state']['base']}, CAND on {r['state']['cand']}")
        lines.extend(f"    {x}" for x in r["lines"])
        lines.append(f"  residentConfidence differs in {r['conf']} frames (no recorded truth; reported only)")
        pooled["frames"] += r["frames"]
        pooled["differ"] += r["differ"]
        pooled["conf"] += r["conf"]
        pooled["a"] += len(r["a"])
        for field in ("aid", "state"):
            for k in ("differ", "base", "cand", "base_own", "cand_own"):
                pooled[field][k] += r[field][k]
    a_ok = pooled["a"] == 0
    aid_ok = pooled["aid"]["cand"] <= pooled["aid"]["base"]
    st_ok = pooled["state"]["cand"] <= pooled["state"]["base"]
    hold = lambda ok: "holds" if ok else "FAILS"
    lines.append(f"pooled over {len(triples)} pairs, {pooled['frames']} frames:")
    lines.append(f"  R5 (a): {pooled['a']} frames or header fields differ outside the walker, withAid, the resident's state and confidence: {hold(a_ok)}")
    lines.append(f"  R5 (b) withAid: on the {pooled['differ']} frames where withAid or the state differ, CAND wrong on {pooled['aid']['cand']}, "
                 f"BASE on {pooled['aid']['base']}: {hold(aid_ok)}")
    lines.append(f"  R5 (b) state: on the same {pooled['differ']} frames, CAND wrong on {pooled['state']['cand']}, BASE on {pooled['state']['base']}: {hold(st_ok)}")
    lines.append(f"  per field, on the frames where that field differs (the same verdict: where a field is equal both runs are right or both wrong): "
                 f"withAid differs in {pooled['aid']['differ']}, CAND wrong on {pooled['aid']['cand_own']}, BASE on {pooled['aid']['base_own']}; "
                 f"the state differs in {pooled['state']['differ']}, CAND wrong on {pooled['state']['cand_own']}, BASE on {pooled['state']['base_own']}")
    lines.append(f"  residentConfidence differs in {pooled['conf']} frames (reported only)")
    lines.append(f"R5: {'pass' if a_ok and aid_ok and st_ok else 'FAIL'}" + ("" if a_ok else " ((a) fails: stop and report; nothing ships)"))
    return lines, a_ok and aid_ok and st_ok


def emit(lines, out):
    text = "\n".join(lines) + "\n"
    if out:
        with open(out, "w") as fh:
            fh.write(text)
    sys.stdout.write(text)


def self_test():
    d = tempfile.mkdtemp(prefix="aid_diag_selftest_", dir=os.environ.get("TMPDIR"))
    table = {"places": [{"name": "the walker's parking place", "at": [2.95, 1.15], "correctionM": [0.2, -0.05], "boundM": 0.09},
                        {"name": "the bedside place", "at": [1.85, 1.9], "correctionM": [0.17, -0.02], "boundM": 0.17}],
             "elsewhere": {"name": "elsewhere", "at": None, "correctionM": None, "boundM": 0.73}}
    walker_at = [1.3, 1.55]  # truly 0.40 m from the standing point
    rec = {"frames": [{"t": t / 10, "people": [{"role": "Resident", "position": [2.3, 2.0], "posture": "Walking", "truthState": "Walking",
                                                  "body": {"layers": [{"clip": "Walking", "weight": 1.0}]}}],
                       "objects": [{"id": "walker", "position": walker_at if t < 25 else [2.95, 1.15], "yawRad": 0.0}]} for t in range(40)]}
    frames = [
        {"t": 1.0, "walker": {"position": [1.3, 1.65], "positionErrorM": 0.73, "bboxPx": [0, 0, 1, 1], "areaPx": 1}},  # 0.30 + 0.73 > 1: bound
        {"t": 1.2, "walker": None},  # no estimate
        {"t": 1.4, "walker": {"position": [1.3, 1.75], "positionErrorM": 0.17}},  # 0.20 + 0.17: no alert, bedside row
        {"t": 1.6, "walker": {"position": [1.3, 0.85], "positionErrorM": 0.05}},  # 1.10 alone: distance
        {"t": 1.8, "walker": {"position": [1.3, 1.65], "positionErrorM": 1.2}},  # covering
        {"t": 2.0, "walker": {"position": [1.3, 1.65], "positionErrorM": 0.71}},  # fit or held: 0.30 + 0.71 > 1: bound
        {"t": 3.0, "walker": {"position": [2.94, 1.16], "positionErrorM": 0.09}},  # truly 1.83: out of reach, skipped
    ]
    for f in frames:
        f.update(people=[{"role": "Resident", "position": [2.3, 2.0], "withAid": f["t"] == 2.0}], residentState="Walking", residentConfidence=0.9)
    perc = {"frames": frames}
    paths = {k: os.path.join(d, k) for k in ("table.json", "rec.json", "perc.json", "dec.txt")}
    for k, v in (("table.json", table), ("rec.json", rec), ("perc.json", perc)):
        json.dump(v, open(paths[k], "w"))
    p = paths["perc.json"]
    dec = [f"  {p} t 1.0 s: truly 0.40 m; perceived 0.30 m ± 0.73 m", f"  {p} t 1.2 s: truly 0.40 m; perceived no estimate",
           f"  {p} t 1.4 s: truly 0.40 m; perceived 0.20 m ± 0.17 m", f"  {p} t 1.6 s: truly 0.40 m; perceived 1.10 m ± 0.05 m",
           f"  {p} t 1.8 s: truly 0.40 m; perceived 0.30 m ± 1.20 m", f"  {p} t 2.0 s: truly 0.40 m; perceived 0.30 m ± 0.71 m",
           f"  {p} t 3.0 s: truly 1.83 m; perceived 1.83 m ± 0.09 m", f"  /other.json t 1.0 s: truly 0.40 m; perceived 0.30 m ± 0.73 m",
           f"{p}: no bound: within reach 6 (false alerts 1), out of reach 1 (misses 0); stated bound: within reach 6 (false alerts 4), out of reach 1 (misses 0)"]
    open(paths["dec.txt"], "w").write("\n".join(dec) + "\n")
    out, problems = decisions(paths["dec.txt"], p, paths["rec.json"], paths["table.json"], 1.0, STAND)
    ok = True

    def check(cond, what):
        nonlocal ok
        if not cond:
            ok = False
            print(f"self-test FAILED: {what}")

    check(problems == [], f"no problems expected, got {problems}")
    check([r["t"] for r in out] == [1.0, 1.2, 1.4, 1.6, 1.8, 2.0], "the in-reach decisions of this file only, in order")
    check([r["term"] for r in out] == ["bound", "no estimate", "none", "distance", "bound", "bound"], f"terms {[r['term'] for r in out]}")
    check([r["src"] for r in out] == ["elsewhere row", "no estimate", "bedside row", "below elsewhere (fit or held)",
                                       "above elsewhere (covering)", "below elsewhere (fit or held)"], f"sources {[r['src'] for r in out]}")
    check(out[2]["place"] == "bedside" and abs(out[2]["raw"][0] - 1.47) < 1e-9, "a bedside row's raw estimate is the corrected one plus the correction")
    check(out[0]["place"] == "elsewhere" and out[4]["place"] == "elsewhere", "no place within 0.6 m: elsewhere")
    check(abs(out[0]["err"] - 0.1) < 1e-9 and out[0]["covered"] and not out[3]["covered"], "true errors and coverage")
    # The scorer's summary disagreeing is a problem.
    open(paths["dec.txt"], "w").write("\n".join(dec[:-1] + [dec[-1].replace("false alerts 4", "false alerts 5")]) + "\n")
    _, problems = decisions(paths["dec.txt"], p, paths["rec.json"], paths["table.json"], 1.0, STAND)
    check(any("summary" in x for x in problems), "a summary mismatch is reported")
    # A printed distance the recomputation does not give is a problem.
    open(paths["dec.txt"], "w").write("\n".join([dec[0].replace("truly 0.40", "truly 0.41")] + dec[1:]) + "\n")
    _, problems = decisions(paths["dec.txt"], p, paths["rec.json"], paths["table.json"], 1.0, STAND)
    check(any("true distance" in x for x in problems), "a true-distance mismatch is reported")
    lines = report_decisions(out, [], 1.0, [])
    check(any("(4 false alerts)" in x or "false alerts (" in x for x in lines), "the cause table is printed")
    check(any(x.startswith("  t 1.8-1.8 s (1)") for x in lines), "runs are printed")
    tl = truth(paths["rec.json"], [("X", p)], [2.0, 2.5])
    check("true state Walking" in tl[0] and "1.097 m from her" in tl[0] and "not moved" in tl[0], f"truth line {tl[0]}")
    check("withAid True (WRONG)" in tl[1] and "state Walking (right)" in tl[1], f"run line {tl[1]}")
    check("moved since the frame before" in tl[2] and "not moved" not in tl[2], f"the walker moved at t 2.5: {tl[2]}")

    # misses and at: a night (02:00) in a bed; the walker parked (truly 1.83 m), in the bathroom
    # from t 2.0 to 2.9 (3.85 m), parked again, and within reach (0.40 m) from t 5.0; she lies in
    # bed until her sit-up at t 4.0.
    layout = {"name": "Care apartment A", "rooms": [{"id": "bedroom", "polygon": [[0, 0], [4.5, 0], [4.5, 4.72], [0, 4.72]]},
                                                    {"id": "bathroom", "polygon": [[4.5, 2.2], [7.12, 2.2], [7.12, 4.72], [4.5, 4.72]]}],
              "furniture": [{"id": "bed", "position": [1.15, 2.75]}]}

    def walker_at2(k):
        return [5.0, 3.0] if 20 <= k < 30 else [1.3, 1.55] if k >= 50 else [2.95, 1.15]

    def state2(k):
        return "LyingInBed" if k < 40 else "SittingOnBedEdge" if k < 45 else "Standing"

    event = {"t": 4.0, "kind": "AidOutOfReach", "severity": "Alert", "message": "Walking aid 1.8 m (± 0.1 m) from the bed", "state": "SittingOnBedEdge"}
    rec2 = {"meta": {"startClockS": 7200.0, "apartment": {"id": "apt-9"}}, "layout": layout,
            "residents": [{"id": "resident-1", "usesWalkingAid": True}], "events": [event],
            "frames": [{"t": k / 10, "people": [{"id": "resident-1", "role": "Resident", "position": [1.15, 2.75], "posture": "Lying",
                                                 "truthState": state2(k), "body": {"layers": [{"clip": "LyingIdle", "weight": 1.0}]}}],
                        "objects": [{"id": "walker", "position": walker_at2(k), "yawRad": 0.0}]} for k in range(60)]}
    frames2 = [(1.0, {"position": [2.94, 1.16], "positionErrorM": 0.09}),  # 1.82: alerts on distance
               (2.0, None),  # no walker: a miss
               (2.5, {"bboxPx": [0, 0, 1, 3], "areaPx": 3, "position": None, "positionErrorM": None}),  # a box without a position: a miss
               (3.2, {"position": [1.3, 1.65], "positionErrorM": 0.17}),  # 0.30 + 0.17: a miss, the bedside row's bound
               (3.3, {"position": [1.3, 1.65], "positionErrorM": 0.17}),  # the same again
               (4.0, {"position": [2.94, 1.16], "positionErrorM": 0.09}),  # the recording's event: a true alert
               (5.5, {"position": [1.3, 0.85], "positionErrorM": 0.05})]  # truly 0.40, 1.10: a false alert
    perc2 = {"frames": [{"t": t, "walker": w, "people": [{"role": "Resident", "position": [1.15, 2.75], "withAid": False}],
                         "residentState": "LyingInBed", "residentConfidence": 0.9} for t, w in frames2]}
    for k, v in (("rec2.json", rec2), ("perc2.json", perc2)):
        paths[k] = os.path.join(d, k)
        json.dump(v, open(paths[k], "w"))
    p2_ = paths["perc2.json"]
    dec2 = [f"  {p2_} t 1.0 s: truly 1.83 m; perceived 1.82 m ± 0.09 m", f"  {p2_} t 2.0 s: truly 3.85 m; perceived no estimate",
            f"  {p2_} t 2.5 s: truly 3.85 m; perceived no estimate", f"  {p2_} t 3.2 s: truly 1.83 m; perceived 0.30 m ± 0.17 m",
            f"  {p2_} t 3.3 s: truly 1.83 m; perceived 0.30 m ± 0.17 m", f"  {p2_} t 4.0 s: truly 1.83 m; perceived 1.82 m ± 0.09 m",
            f"  {p2_} t 5.5 s: truly 0.40 m; perceived 1.10 m ± 0.05 m", f"  /other.json t 2.0 s: truly 3.85 m; perceived no estimate",
            f"{p2_}: no bound: within reach 1 (false alerts 1), out of reach 6 (misses 4); stated bound: within reach 1 (false alerts 1), out of reach 6 (misses 4)"]
    paths["dec2.txt"] = os.path.join(d, "dec2.txt")
    open(paths["dec2.txt"], "w").write("\n".join(dec2) + "\n")
    mo, beyond, ups, problems, apt = misses(paths["dec2.txt"], p2_, paths["rec2.json"], paths["table.json"], 1.0, STAND)
    check(problems == [], f"misses: no problems expected, got {problems}")
    check(beyond == 6 and [r["t"] for r in mo] == [2.0, 2.5, 3.2, 3.3], f"misses: {beyond} beyond, at {[r['t'] for r in mo]}")
    check([miss_cause(r) for r in mo] == ["no estimate", "no estimate", "bound short of the true error (bedside row)",
                                          "bound short of the true error (bedside row)"], f"causes {[miss_cause(r) for r in mo]}")
    check([r["held"] for r in mo] == ["no walker", "a box without a position", "an estimate", "an estimate"], f"frames {[r['held'] for r in mo]}")
    check([r["same"] for r in mo] == [None, None, False, True], f"same as the frame before {[r['same'] for r in mo]}")
    check([r["room"] for r in mo] == ["bathroom", "bathroom", "bedroom", "bedroom"] and [r["moved"] for r in mo] == [True, False, False, False],
          f"rooms {[r['room'] for r in mo]}, moved {[r['moved'] for r in mo]}")
    check(all(r["could_sit_up"] and r["in_bed"] and r["night"] and r["uses_aid"] for r in mo), "she could sit up at each miss")
    check(ups == [4.0] and apt[0] == "apt-9" and "bed at [1.15, 2.75]" in apt[1], f"sit-ups {ups}, apartment {apt}")
    ml = report_misses(mo, beyond, ups, problems, 1.0, apt[0], [])
    check("  no estimate: 2 (50.0 %)" in ml and any(x.startswith("misses where she could sit up") and x.endswith("4 of 4") for x in ml),
          "the misses' cause table and sit-up count are printed")
    check(any(x.startswith("  apt-9 t 3.3 s") and "nearest true sit-up t 4.0 s (-0.7 s)" in x for x in ml), "each miss names its nearest sit-up")
    open(paths["dec2.txt"], "w").write("\n".join(dec2[:-1] + [dec2[-1].replace("stated bound: within reach 1 (false alerts 1), out of reach 6 (misses 4)",
                                                                                "stated bound: within reach 1 (false alerts 1), out of reach 6 (misses 3)")]) + "\n")
    check(any("summary" in x for x in misses(paths["dec2.txt"], p2_, paths["rec2.json"], paths["table.json"], 1.0, STAND)[3]),
          "a misses summary mismatch is reported")
    ao, problems, _ = at_times(p2_, paths["rec2.json"], paths["table.json"], [4.0, 3.2, 5.5], 1.0, STAND)
    check(problems == [], f"at: no problems expected, got {problems}")
    check([r["verdict"] for r in ao] == ["a TRUE alert", "no alert: a MISS", "a FALSE alert"], f"verdicts {[r['verdict'] for r in ao]}")
    check(len(ao[0]["events"]) == 1 and ao[1]["events"] == [], "the recording's event is found at its t only")
    ao, problems, _ = at_times(p2_, paths["rec2.json"], paths["table.json"], [3.29, 0.5], 1.0, STAND)
    check(len(ao) == 1 and ao[0]["t"] == 3.2 and ao[0]["at"] == 3.29 and ao[0]["rec_t"] == 3.3,
          "a care tick holds the last frame at or before it (3.2, not the nearer 3.3); the truth is at the tick")
    check(problems == ["t 0.5: no perception frame at or before it"], f"no frame before the first: {problems}")
    event["message"] = "Walking aid 1.9 m (± 0.1 m) from the bed"
    json.dump(rec2, open(paths["rec2.json"], "w"))
    ao, problems, _ = at_times(p2_, paths["rec2.json"], None, [4.0], 1.0, STAND)
    check(any("the event says 1.9 m" in x for x in problems), f"an event the recomputed d does not give is reported: {problems}")
    check(ao[0]["src"] == "not classified (no table)", "without a table the source is not classified")
    check(is_night(7200.0) and is_night(21 * 3600.0) and is_night(86400.0 + 7200.0) and not is_night(7 * 3600.0) and not is_night(12 * 3600.0),
          "the night window is 21:00-07:00")
    check(room_of([9.0, 9.0], layout) == "outside the rooms", "a point outside the layout")

    # inbed (rule 2's R3) on dec2: at 02:00, in bed until her sit-up at t 4.0. Out of reach in bed:
    # t 1.0 (alerts), 2.0, 2.5, 3.2 and 3.3 (misses); t 4.0 (sitting up) and t 5.5 (standing, in
    # reach, a false alert) are not in bed.
    # The night window is resident-1's commissioned plan in a home file (21:00-07:00 here).
    def home_file(start, end, rid="resident-1"):
        paths["home.json"] = os.path.join(d, "home.json")
        json.dump({"residents": [{"residentId": rid, "alarmThresholds": {"nightStart": start, "nightEnd": end, "aidReachM": None}}]},
                  open(paths["home.json"], "w"))
        return home_windows(paths["home.json"])[1]

    check(clock_s("21:30", "x") == 77400.0 and clock_s("07:00", "x") == 25200.0, "clock_s parses HH:MM")
    for bad in ("7:00", "24:00", "21:60", "21-00", "ab:cd", None):
        try:
            clock_s(bad, "x")
            check(False, f"clock_s takes {bad!r}")
        except ValueError:
            pass
    wins = home_file("21:00", "07:00")
    check(wins == {"resident-1": (75600.0, 25200.0)} and len(home_windows(paths["home.json"])[0]) == 64, f"home_windows {wins}")
    open(paths["dec2.txt"], "w").write("\n".join(dec2) + "\n")
    res = inbed(paths["dec2.txt"], [(p2_, paths["rec2.json"])], 1.0, STAND, wins)
    check(res[0][1] == [] and res[0][3] == ("resident-1", (75600.0, 25200.0)), f"inbed: no problems expected, got {res[0][1]}, window {res[0][3]}")
    check(res[0][0] == {"bed": [0, 0, 5, 4], "all": [1, 1, 6, 4]}, f"inbed counts {res[0][0]}")
    il, ip = report_inbed([(p2_, paths["rec2.json"])], res, 1.0, [])
    check("pooled: in bed at night: within reach 0 (false alerts 0), out of reach 5 (misses 4)" in il and ip == [], f"inbed report {il}")
    check(any("night 21:00-07:00 (resident-1's commissioned plan); in bed at night" in x for x in il), f"inbed report names the window {il}")
    for f in rec2["frames"]:
        f["people"][0]["truthState"] = "SittingInBed"
    json.dump(rec2, open(paths["rec2.json"], "w"))
    res = inbed(paths["dec2.txt"], [(p2_, paths["rec2.json"])], 1.0, STAND, wins)
    check(res[0][0]["bed"] == [1, 1, 6, 4], f"inbed: in bed all night, the false alert at t 5.5 is kept: {res[0][0]}")
    # A commissioned window that ends before 02:00 keeps nothing at 02:00; one from 01:30 keeps all.
    res = inbed(paths["dec2.txt"], [(p2_, paths["rec2.json"])], 1.0, STAND, home_file("22:00", "01:00"))
    check(res[0][1] == [] and res[0][0]["bed"] == [0, 0, 0, 0] and res[0][0]["all"] == [1, 1, 6, 4], f"inbed: night 22:00-01:00 at 02:00 keeps nothing: {res[0]}")
    res = inbed(paths["dec2.txt"], [(p2_, paths["rec2.json"])], 1.0, STAND, home_file("01:30", "02:30"))
    check(res[0][0]["bed"] == [1, 1, 6, 4], f"inbed: night 01:30-02:30 at 02:00 keeps all: {res[0][0]}")
    rec2["meta"]["startClockS"] = 12 * 3600.0
    json.dump(rec2, open(paths["rec2.json"], "w"))
    res = inbed(paths["dec2.txt"], [(p2_, paths["rec2.json"])], 1.0, STAND, wins)
    check(res[0][0]["bed"] == [0, 0, 0, 0] and res[0][0]["all"] == [1, 1, 6, 4], f"inbed: at noon nothing is kept: {res[0][0]}")
    res = inbed(paths["dec2.txt"], [(p2_, paths["rec2.json"])], 1.0, STAND, home_file("21:00", "07:00", rid="resident-2"))
    check(res[0][0]["all"] == [0, 0, 0, 0] and any("resident-1 has no commissioned plan" in x for x in res[0][1]), f"inbed: a resident the home lacks: {res[0][1]}")
    rec2["residents"].append({"id": "resident-2", "usesWalkingAid": False})
    json.dump(rec2, open(paths["rec2.json"], "w"))
    res = inbed(paths["dec2.txt"], [(p2_, paths["rec2.json"])], 1.0, STAND, wins)
    check(any("lists 2 residents" in x for x in res[0][1]), f"inbed: two residents: {res[0][1]}")
    rec2["residents"].pop()
    json.dump(rec2, open(paths["rec2.json"], "w"))
    open(paths["dec2.txt"], "w").write("\n".join(["night window 21:00-07:00"] + dec2) + "\n")
    res = inbed(paths["dec2.txt"], [(p2_, paths["rec2.json"])], 1.0, STAND, wins)
    check(any("line 1 names a night" in x for x in res[0][1]), f"inbed: a log that names a night stops: {res[0][1]}")
    open(paths["dec2.txt"], "w").write("\n".join(dec2[:-1] + [dec2[-1].replace("out of reach 6 (misses 4)", "out of reach 7 (misses 4)")]) + "\n")
    res = inbed(paths["dec2.txt"], [(p2_, paths["rec2.json"])], 1.0, STAND, wins)
    check(any("summary" in x for x in res[0][1]), f"inbed: a summary mismatch is reported: {res[0][1]}")
    rec2["meta"]["startClockS"] = 7200.0
    for k, f in enumerate(rec2["frames"]):
        f["people"][0]["truthState"] = state2(k)

    # r5 (rule 2's R5): BASE and CAND over rec2's frames. At t 2.0 CAND's withAid is True (she lies
    # in bed: CAND wrong); at t 4.2 BASE still says LyingInBed (she sits up: BASE wrong); the
    # confidence differs at t 4.2 and 5.0; the walker differs at t 1.0, which R5 leaves out.
    json.dump(rec2, open(paths["rec2.json"], "w"))

    def r5_frame(t, aid=False, state="LyingInBed", conf=0.9, staff_aid=False, wx=2.9):
        return {"t": t, "walker": {"position": [wx, 1.1]}, "residentState": state, "residentConfidence": conf,
                "people": [{"role": "Resident", "position": [1.15, 2.75], "withAid": aid}, {"role": "Staff", "position": [3.0, 3.0], "withAid": staff_aid}]}

    # At t 4.2 both runs also say withAid True while she sits up (both wrong): the literal set (the
    # frames where either field differs) counts it for both runs, the per-field set does not.
    base = {"recording": "r", "spec": {"m": 1}, "frames": [r5_frame(1.0), r5_frame(2.0), r5_frame(4.2, aid=True), r5_frame(5.0, state="Standing")]}
    cand = {"recording": "r", "spec": {"m": 1}, "frames": [r5_frame(1.0, wx=2.5), r5_frame(2.0, aid=True), r5_frame(4.2, aid=True, state="SittingOnBedEdge", conf=0.8),
                                                           r5_frame(5.0, state="Standing", conf=0.7)]}
    for k, v in (("base.json", base), ("cand.json", cand)):
        paths[k] = os.path.join(d, k)
        json.dump(v, open(paths[k], "w"))
    r = r5(paths["base.json"], paths["cand.json"], paths["rec2.json"])
    check(r["a"] == [] and r["differ"] == 2 and r["conf"] == 2, f"r5: (a) {r['a']}, differing {r['differ']}, confidence {r['conf']}")
    check(r["aid"] == {"differ": 1, "base": 1, "cand": 2, "base_own": 0, "cand_own": 1}
          and r["state"] == {"differ": 1, "base": 1, "cand": 0, "base_own": 1, "cand_own": 0}, f"r5: withAid {r['aid']}, state {r['state']}")
    rl, passed = report_r5([(paths["base.json"], paths["cand.json"], paths["rec2.json"])], [r], [])
    check(not passed and "  R5 (b) withAid: on the 2 frames where withAid or the state differ, CAND wrong on 2, BASE on 1: FAILS" in rl
          and "  R5 (b) state: on the same 2 frames, CAND wrong on 0, BASE on 1: holds" in rl and "R5: FAIL" in rl, f"r5 report {rl}")
    check(any("withAid differs in 1, CAND wrong on 1, BASE on 0; the state differs in 1, CAND wrong on 0, BASE on 1" in x for x in rl), f"r5 per field {rl}")
    rl, passed = report_r5([(paths["base.json"], paths["base.json"], paths["rec2.json"])], [r5(paths["base.json"], paths["base.json"], paths["rec2.json"])], [])
    check(passed and "R5: pass" in rl, f"r5: a run against itself passes: {rl}")
    cand["frames"][0] = r5_frame(1.0, staff_aid=True)
    cand["frames"][3]["falls"] = []
    json.dump(cand, open(paths["cand.json"], "w"))
    r = r5(paths["base.json"], paths["cand.json"], paths["rec2.json"])
    check(r["a"] == ["t 1.0: people differ", "t 5.0: falls differ"], f"r5: another person's withAid and any other field are (a): {r['a']}")
    rl, passed = report_r5([(paths["base.json"], paths["cand.json"], paths["rec2.json"])], [r], [])
    check(not passed and any(x.startswith("R5: FAIL ((a) fails") for x in rl), f"r5: (a) fails the bar: {rl}")
    cand["frames"] = cand["frames"][:3]
    json.dump(cand, open(paths["cand.json"], "w"))
    r = r5(paths["base.json"], paths["cand.json"], paths["rec2.json"])
    check(r["a"] == ["the frame counts differ: 4 and 3"], f"r5: the frame counts: {r['a']}")
    print("self-test OK" if ok else "self-test FAILED")
    return 0 if ok else 1


def main(argv):
    if argv[:1] == ["--self-test"]:
        return self_test()
    if not argv or argv[0] not in ("decisions", "truth", "misses", "at", "inbed", "r5"):
        sys.stderr.write(__doc__)
        return 2
    mode, rest = argv[0], argv[1:]
    opts = {"--reach": "1.0", "--cite": None, "--out": None}
    stand, runs_, times, pairs = STAND, [], [], []
    i = 0
    while i < len(rest):
        a = rest[i]
        if a == "--pair":
            n = 3 if mode == "r5" else 2
            group = rest[i + 1:i + 1 + n]
            if len(group) != n or any(x.startswith("--") for x in group):
                sys.stderr.write(f"--pair takes {n} paths\n")
                return 2
            pairs.append(tuple(group))
            i += 1 + n
        elif a == "--stand":
            stand = (float(rest[i + 1]), float(rest[i + 2]))
            i += 3
        elif a == "--run":
            name, _, path = rest[i + 1].partition("=")
            runs_.append((name, path))
            i += 2
        elif a == "--times":
            i += 1
            while i < len(rest) and not rest[i].startswith("--"):
                times.append(float(rest[i]))
                i += 1
        elif a.startswith("--") and i + 1 < len(rest):
            opts[a] = rest[i + 1]
            i += 2
        else:
            sys.stderr.write(f"unknown argument {a}\n")
            return 2
    head = [f"# {opts['--cite']}"] if opts["--cite"] else []
    if mode == "inbed":
        if "--dec" not in opts or "--home" not in opts or not pairs:
            sys.stderr.write("inbed needs --dec, --home and --pair\n")
            return 2
        reach = float(opts["--reach"])
        home_sha, windows = home_windows(opts["--home"])
        head += [f"inbed {opts['--dec']} (rule 2's R3: her true state LyingInBed or SittingInBed, at night); reach {reach} m; standing point {stand}",
                 f"night: the product's night window; the decision log records none, so each apartment's is its resident's commissioned "
                 f"alarm thresholds (nightStart, nightEnd) in {opts['--home']} (sha256 {home_sha})"]
        lines, problems = report_inbed(pairs, inbed(opts["--dec"], pairs, reach, stand, windows), reach, head)
        emit(lines, opts["--out"])
        return 1 if problems else 0
    if mode == "r5":
        if not pairs:
            sys.stderr.write("r5 needs --pair BASE CAND REC\n")
            return 2
        head += ["r5 (rule 2's R5)"]
        lines, passed = report_r5(pairs, [r5(b, c, r) for b, c, r in pairs], head)
        emit(lines, opts["--out"])
        return 0 if passed else 1
    if mode == "decisions":
        need = ("--dec", "--perc", "--rec", "--table")
        if any(k not in opts for k in need):
            sys.stderr.write("decisions needs --dec --perc --rec --table\n")
            return 2
        reach = float(opts["--reach"])
        head += [f"decisions {opts['--dec']}", f"  perception {opts['--perc']}", f"  recording {opts['--rec']}",
                 f"  table {opts['--table']}; reach {reach} m; standing point {stand}"]
        out, problems = decisions(opts["--dec"], opts["--perc"], opts["--rec"], opts["--table"], reach, stand)
        emit(report_decisions(out, problems, reach, head), opts["--out"])
        return 1 if problems else 0
    if mode == "misses":
        if any(k not in opts for k in ("--dec", "--perc", "--rec", "--table")):
            sys.stderr.write("misses needs --dec --perc --rec --table\n")
            return 2
        reach = float(opts["--reach"])
        head += [f"misses {opts['--dec']}", f"  perception {opts['--perc']}", f"  recording {opts['--rec']}",
                 f"  table {opts['--table']}; reach {reach} m; standing point {stand}"]
        out, beyond, ups, problems, apt = misses(opts["--dec"], opts["--perc"], opts["--rec"], opts["--table"], reach, stand)
        head.append(f"  apartment {apt[0]}: {apt[1]}")
        emit(report_misses(out, beyond, ups, problems, reach, apt[0], head), opts["--out"])
        return 1 if problems else 0
    if mode == "at":
        if any(k not in opts for k in ("--perc", "--rec")) or not times:
            sys.stderr.write("at needs --perc, --rec and --times\n")
            return 2
        reach = float(opts["--reach"])
        head += [f"at {opts['--perc']}", f"  recording {opts['--rec']}",
                 f"  table {opts.get('--table') or 'none (the bound source is not classified)'}; reach {reach} m; standing point {stand}"]
        out, problems, apt = at_times(opts["--perc"], opts["--rec"], opts.get("--table"), times, reach, stand)
        head.append(f"  apartment {apt[0]}: {apt[1]}")
        emit(report_at(out, problems, reach, apt[0], head), opts["--out"])
        return 1 if problems else 0
    if "--rec" not in opts or not runs_ or not times:
        sys.stderr.write("truth needs --rec, --run and --times\n")
        return 2
    head += [f"truth {opts['--rec']}"] + [f"  {n}: {p}" for n, p in runs_]
    emit(head + truth(opts["--rec"], runs_, times), opts["--out"])
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
