"""An ADAPTER we add, not a fix: one beam layout for every laser message of a CARMEN log, so a
method that models a single laser from the first scan (slam_toolbox: Karto's LaserRangeFinder is
made from the first scan, and LaserRangeFinder::Validate refuses any scan with another beam count,
lib/karto_sdk/src/Karto.cpp:209-217 in slam_toolbox 2.6.10) can read a log whose messages mix
layouts. The conversion to the bag (carmen_to_rosbag2.py) is faithful and stays as it is: each
LaserScan keeps its message's own count, start angle and increment. Every method then reads the
same adapted log: the port reads the .clf, the baselines its export's bag.

    python -I carmen_uniform_beams.py layouts LOG.clf [LOG.clf ...] [--out layouts.json]
    python -I carmen_uniform_beams.py adapt --clf LOG.clf --out LOG.uniform.clf --record LOG.uniform.json
    python -I test_carmen_uniform_beams.py                                      (self-test, no dataset)

The rule (ROBOTLASER1 messages; every other line is written byte for byte as it is):
- A message's beam i lies at start_angle + i * angular_resolution: CARMEN's laser config
  (laser_messages.h, rev 3128, lines 66-69: start_angle "angle of the first beam relative to the
  center of the laser", fov, angular_resolution), read per message by readlog.c (rev 3128,
  carmen_string_to_robot_laser_message, lines 524-531) and walked beam by beam by robot_laser.c
  (rev 3128, lines 342-346: theta = start_angle ...; theta += angular_resolution).
- The common grid: every message must log the same angular_resolution r; their start angles must
  fall on m evenly spaced offsets modulo r; the grid's step is r / m, from the smallest start
  angle to the largest last-beam angle (fr-clinic: r = 1 degree, starts at -90, -89.75, -89.5 and
  -89.25 degrees, a 0.25-degree interlaced sweep: 721 slots from -90 to +90 degrees).
- Each message: start_angle, fov, angular_resolution and num_readings become the grid's; each
  logged reading goes to its own declared angle's slot (how far that moves it is recorded: at most
  the rounding of the logged six-decimal values); every other slot gets the log's own invalid
  reading, the one value it writes above maximum_range ("the maximum valid range of a
  measurement", laser_messages.h line 70; fr-clinic writes 81.910 above 81.9), which every method
  here treats as no measurement: the port (vigil_slam_log.rs: a range is kept only if
  0 < r <= maximum_range), Cartographer (cartographer_ros msg_conversion.cpp:148: range_min <= r <=
  range_max), Karto's map (Karto.h:6169: r >= maxRange is ignored). Not NaN: the frozen port's
  reader refuses a non-finite reading (vigil_slam_log.rs:172).
- Refused, not guessed: messages with different angular resolutions, unevenly spaced start
  offsets, remissions, or not exactly one value above maximum_range.
"""

from __future__ import annotations

import argparse
import collections
import hashlib
import json
import os
import sys

TAGS = ("FLASER", "ROBOTLASER1")
# ROBOTLASER1 fields (readlog.c, carmen_string_to_robot_laser_message): tag, laser_type,
# start_angle, fov, angular_resolution, maximum_range, accuracy, remission_mode, num_readings,
# readings..., num_remissions, remissions..., then poses, velocities, timestamps.
START, FOV, RES, MAXR, NUM = 2, 3, 4, 5, 8


def sha256(path: str) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def layouts(clf: str) -> dict:
    """Every laser message's layout as logged, counted: (tag, beams, start, fov, resolution;
    FLASER logs only its beam count: CARMEN assigns it start -pi/2 and guesses fov and resolution
    from the count, readlog.c lines 401-404)."""
    lay, beams = collections.Counter(), collections.Counter()
    with open(clf, errors="replace") as f:
        for line in f:
            tok = line.split()
            if not tok or tok[0] not in TAGS:
                continue
            if tok[0] == "FLASER":
                n = int(tok[1])
                lay[("FLASER", n, None, None, None)] += 1
            else:
                n = int(tok[NUM])
                lay[("ROBOTLASER1", n, float(tok[START]), float(tok[FOV]), float(tok[RES]))] += 1
            beams[n] += 1
    rows = [{"tag": t, "beams": n, "start_angle": s, "fov": fv, "angular_resolution": r, "messages": c}
            for (t, n, s, fv, r), c in sorted(lay.items(), key=lambda kv: -kv[1])]
    return {"clf": os.path.abspath(clf), "sha256": sha256(clf), "laser_messages": sum(beams.values()),
            "beam_counts": {str(k): beams[k] for k in sorted(beams)}, "mixed_beam_counts": len(beams) > 1,
            "layouts": rows, "mixed_layouts": len(rows) > 1}


def grid(messages: list[tuple[float, float, int]], tol: float = 0.05) -> dict:
    """The common grid of (start, resolution, beams) layouts (module docs). tol: how far, in grid
    steps, a declared angle may sit from its slot."""
    res = {r for _, r, _ in messages}
    if len(res) != 1:
        raise ValueError(f"angular resolutions differ: {sorted(res)}")
    r = res.pop()
    starts = sorted({s for s, _, _ in messages})
    g0 = starts[0]
    # Each start's offset from the first, in resolutions, modulo one; offsets within 1e-3 of each
    # other (or of a whole resolution) are one offset: the logged values have six decimals.
    raw = sorted((((s - g0) / r) % 1.0) for s in starts)
    offsets = []
    for o in (0.0 if o > 1 - 1e-3 else o for o in raw):
        if not offsets or o - offsets[-1] > 1e-3:
            offsets.append(o)
    m = len(offsets)
    step = r / m
    for k, o in enumerate(offsets):
        if abs(o * m - k) > tol:
            raise ValueError(f"start offsets {offsets} are not evenly spaced over the resolution")
    end = max(s + (n - 1) * r for s, _, n in messages)
    slots = round((end - g0) / step) + 1
    return {"start_angle": g0, "step": step, "slots": slots, "fov": (slots - 1) * step, "offsets": m}


def place(start: float, res: float, n: int, g: dict, tol: float = 0.05) -> tuple[list[int], float]:
    """Each beam's slot on the grid, and the largest distance (rad) from a declared angle to its slot."""
    idx, worst = [], 0.0
    for i in range(n):
        x = (start + i * res - g["start_angle"]) / g["step"]
        j = round(x)
        if abs(x - j) > tol or not 0 <= j < g["slots"]:
            raise ValueError(f"beam {i} at {start + i * res} is not on the grid")
        idx.append(j)
        worst = max(worst, abs(x - j) * g["step"])
    if len(set(idx)) != n:
        raise ValueError("two beams of one message share a slot")
    return idx, worst


def adapt(clf: str, out: str, carmen_docs: str | None = None) -> dict:
    """Write the adapted log (module docs) and return its record."""
    msgs, above = [], collections.Counter()
    with open(clf, errors="replace") as f:
        for line in f:
            tok = line.split()
            if tok and tok[0] == "FLASER":
                raise ValueError("FLASER messages: the adapter reads ROBOTLASER1 layouts only")
            if not tok or tok[0] != "ROBOTLASER1":
                continue
            n, maxr = int(tok[NUM]), float(tok[MAXR])
            if int(tok[NUM + 1 + n]) != 0:
                raise ValueError("a message with remissions: not handled")
            msgs.append((float(tok[START]), float(tok[RES]), n))
            above.update(w for w in tok[NUM + 1:NUM + 1 + n] if float(w) > maxr)
    if not msgs:
        raise ValueError(f"{clf}: no ROBOTLASER1 message")
    if len(above) != 1:
        raise ValueError(f"the log writes {len(above)} distinct values above maximum_range ({sorted(above)[:5]}): one is needed as its invalid reading")
    pad = next(iter(above))
    g = grid(msgs)
    worst, padded, written = 0.0, 0, 0
    with open(clf, errors="replace", newline="") as f, open(out, "w", newline="") as o:
        for line in f:
            tok = line.split()
            if not tok or tok[0] != "ROBOTLASER1":
                o.write(line)
                continue
            n = int(tok[NUM])
            idx, w = place(float(tok[START]), float(tok[RES]), n, g)
            worst = max(worst, w)
            readings = [pad] * g["slots"]
            for i, j in enumerate(idx):
                readings[j] = tok[NUM + 1 + i]
            padded += g["slots"] - n
            new = (tok[:START] + [repr(g["start_angle"]), repr(g["fov"]), repr(g["step"])] + tok[RES + 1:NUM]
                   + [str(g["slots"])] + readings + tok[NUM + 1 + n:])
            o.write(" ".join(new) + line[len(line.rstrip("\r\n")):])  # the line's own ending
            written += 1
    return {"what": "uniform-beam ADAPTER (not a fix): one beam layout for every ROBOTLASER1 message (carmen_uniform_beams.py docs)",
            "input": {"clf": os.path.abspath(clf), "sha256": sha256(clf)}, "output": {"clf": os.path.abspath(out), "sha256": sha256(out)},
            "tool": {"path": os.path.abspath(__file__), "sha256": sha256(os.path.abspath(__file__))},
            "grid": g, "invalid_reading": pad, "messages": written, "padded_slots": padded,
            "largest_angle_move_rad": worst, "layouts_before": layouts(clf)["layouts"], "layouts_after": layouts(out)["layouts"],
            "carmen_sources": carmen_sources(carmen_docs)}


# The CARMEN rev 3128 files the rule cites, with the lines it cites (module docs).
CITED = {"laser_messages.h": "lines 66-70 (carmen_laser_laser_config_t: start_angle, fov, angular_resolution, maximum_range)",
         "readlog.c": "lines 524-531 (carmen_string_to_robot_laser_message reads them per message)",
         "robot_laser.c": "lines 342-346 (theta = start_angle ...; theta += angular_resolution, beam by beam)"}


def carmen_sources(d: str | None) -> dict:
    """The cited files with their sha256, where this checkout keeps them (code/target-recon/src/carmen-docs)."""
    return {f: {"cited": c, "sha256": sha256(os.path.join(d, f)) if d and os.path.exists(os.path.join(d, f)) else None} for f, c in CITED.items()}


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    sub = ap.add_subparsers(dest="what", required=True)
    lp = sub.add_parser("layouts")
    lp.add_argument("clf", nargs="+")
    lp.add_argument("--out")
    adp = sub.add_parser("adapt")
    adp.add_argument("--clf", required=True)
    adp.add_argument("--out", required=True)
    adp.add_argument("--record", required=True)
    adp.add_argument("--carmen-docs", help="the directory holding the cited CARMEN files (their sha256 go in the record)")
    a = ap.parse_args(argv)
    if a.what == "layouts":
        res = [layouts(c) for c in a.clf]
        for r in res:
            print(f"{os.path.basename(r['clf'])}: {r['laser_messages']} laser messages, beam counts {r['beam_counts']}, "
                  f"{len(r['layouts'])} layout(s){' (MIXED beam counts)' if r['mixed_beam_counts'] else ''}")
        if a.out:
            with open(a.out, "w") as f:
                json.dump(res, f, indent=1)
        return 0
    if os.path.abspath(a.out) == os.path.abspath(a.clf):
        ap.error("--out must not be the input")
    rec = adapt(a.clf, a.out, a.carmen_docs)
    with open(a.record, "w") as f:
        json.dump(rec, f, indent=1)
    print(f"{rec['messages']} messages on a {rec['grid']['slots']}-slot grid (step {rec['grid']['step']:.9f} rad), "
          f"{rec['padded_slots']} slots given {rec['invalid_reading']}; largest angle move {rec['largest_angle_move_rad']:.2e} rad")
    return 0


if __name__ == "__main__":
    sys.exit(main())
