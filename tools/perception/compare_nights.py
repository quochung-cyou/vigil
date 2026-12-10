#!/usr/bin/env python3
"""Compare the room node's perception between runs of the same care-home night
(e.g. VigilNet v1 against v2), from vigil_wing_record output directories.

    python3 tools/perception/compare_nights.py --run v1=DIR --run v2=DIR \
        --apartment apt-1 --apartment apt-3 [--at apt-1:191.8] [--out FILE]
    python3 tools/perception/compare_nights.py --check     self-test, no files

Per run and apartment, all from the run's own files (wing_night.json,
wing_night_<apt>.json, wing_night_<apt>_perception.json):
- the summary's detections: each true event, when it was detected (or MISSED);
- false floor: perception frames whose resident state is on the floor while
  the truth is not, grouped into episodes (start, end, the perceived state);
- the walking aid: the perceived walker position against the true walker
  (the recording frame at the same time), median / p95 / max error and the
  spans where it is off by more than JUMP_M;
- --at APT:T: the people the room node reported at the perception frame
  nearest T, each with its role, position, the nearest true person and
  whether the role matches.
Numbers are printed from the files; nothing is typed in.
"""

from __future__ import annotations

import argparse
import json
import statistics
import sys
from pathlib import Path

FLOOR = {"LyingOnFloor", "SittingOnFloor"}
# Perceived walker this far from the truth counts as off (the aid's half length + margin), m [D].
JUMP_M = 0.5


def load(d: Path, apt: str) -> tuple[dict, dict, dict]:
    wing = json.loads((d / "wing_night.json").read_text())
    rec = json.loads((d / f"wing_night_{apt}.json").read_text())
    per = json.loads((d / f"wing_night_{apt}_perception.json").read_text())
    return wing, rec, per


def nearest(frames: list[dict], t: float) -> dict:
    return min(frames, key=lambda f: abs(f["t"] - t))


def spans(times: list[tuple[float, str]], gap: float) -> list[tuple[float, float, str]]:
    """Consecutive (t, label) runs: a new span when the label changes or the gap exceeds `gap`."""
    out: list[list] = []
    for t, label in times:
        if out and out[-1][2] == label and t - out[-1][1] <= gap:
            out[-1][1] = t
        else:
            out.append([t, t, label])
    return [(a, b, s) for a, b, s in out]


def dist(a, b) -> float:
    return ((a[0] - b[0]) ** 2 + (a[1] - b[1]) ** 2) ** 0.5


def summarize(wing: dict, rec: dict, per: dict, apt: str, at: list[float]) -> dict:
    summ = next(s for s in wing["summaries"] if s["apartmentId"] == apt)
    frames = per["frames"]
    dt = statistics.median(b["t"] - a["t"] for a, b in zip(frames, frames[1:])) if len(frames) > 1 else 0.2
    false_floor = [
        (f["t"], f["residentState"])
        for f in frames
        if f["residentState"] in FLOOR and f.get("truthState") is not None and f["truthState"] not in FLOOR
    ]
    rec_frames = rec["frames"]
    errors, off = [], []
    for f in frames:
        w = f.get("walker")
        if not w or w.get("position") is None:
            continue
        truth = nearest(rec_frames, f["t"])
        objs = [o for o in truth.get("objects", []) if o["id"] == "walker"]
        if not objs:
            continue
        e = dist(w["position"], objs[0]["position"])
        errors.append(e)
        if e > JUMP_M:
            off.append((f["t"], "off"))
    roles = []
    for t in at:
        f = nearest(frames, t)
        truth = nearest(rec_frames, t)
        for p in f["people"]:
            pos = p.get("position")
            near = min(truth["people"], key=lambda q: dist(pos, q["position"])) if pos and truth["people"] else None
            roles.append(
                {
                    "t": f["t"],
                    "role": p["role"],
                    "position": pos,
                    "posture": p.get("posture"),
                    "nearestTrue": near["id"] if near else None,
                    "nearestTrueRole": near["role"] if near else None,
                    "distanceM": round(dist(pos, near["position"]), 2) if near and pos else None,
                }
            )
    return {
        "detections": summ["detection"],
        "falseAlerts": summ.get("falseAlerts"),
        "falseFloor": spans(false_floor, 1.5 * dt),
        "walkerFrames": len(errors),
        "walkerErrorM": (
            [round(statistics.median(errors), 3), round(sorted(errors)[int(0.95 * (len(errors) - 1))], 3), round(max(errors), 3)]
            if errors
            else None
        ),
        "walkerOff": spans(off, 1.5 * dt),
        "roles": roles,
    }


def totals(d: Path) -> dict:
    """Every apartment of a run: true events detected per kind, and false alerts."""
    wing = json.loads((d / "wing_night.json").read_text())
    kinds: dict[str, list[int]] = {}
    false_alerts = 0
    for s in wing["summaries"]:
        false_alerts += s.get("falseAlerts") or 0
        for det in s["detection"]:
            k = kinds.setdefault(det["kind"], [0, 0])
            k[0] += 1
            k[1] += det["detectedT"] is not None
    return {"kinds": kinds, "falseAlerts": false_alerts, "apartments": len(wing["summaries"])}


def totals_report(runs: dict[str, dict]) -> str:
    names = list(runs)
    kinds = sorted({k for r in runs.values() for k in r["kinds"]})
    lines = ["## Whole home\n", "| event | " + " | ".join(names) + " |", "|---|" + "---|" * len(names)]
    for k in kinds:
        cells = [f"{r['kinds'][k][1]}/{r['kinds'][k][0]}" if k in r["kinds"] else "-" for r in runs.values()]
        lines.append(f"| {k} detected | " + " | ".join(cells) + " |")
    lines.append("| false alerts | " + " | ".join(str(r["falseAlerts"]) for r in runs.values()) + " |")
    return "\n".join(lines) + "\n"


def report(runs: dict[str, dict[str, dict]]) -> str:
    lines = []
    apts = sorted({a for r in runs.values() for a in r})
    for apt in apts:
        lines.append(f"## {apt}\n")
        for name, by_apt in runs.items():
            s = by_apt.get(apt)
            if s is None:
                continue
            det = ", ".join(
                f"{d['kind']} {d['trueT']:.1f}->" + (f"{d['detectedT']:.1f} ({d['timeToDetectS']:.1f} s)" if d["detectedT"] is not None else "MISSED")
                for d in s["detections"]
            )
            lines.append(f"**{name}**: {det}; false alerts {s['falseAlerts']}")
            ff = "; ".join(f"{a:.1f}-{b:.1f} s {st}" for a, b, st in s["falseFloor"]) or "none"
            lines.append(f"- false floor (perceived on the floor, truth not): {ff}")
            if s["walkerErrorM"]:
                m, p95, mx = s["walkerErrorM"]
                offs = "; ".join(f"{a:.1f}-{b:.1f} s" for a, b, _ in s["walkerOff"]) or "none"
                lines.append(f"- walker: {s['walkerFrames']} frames, error median {m} m, p95 {p95} m, max {mx} m; off by > {JUMP_M} m: {offs}")
            for r in s["roles"]:
                ok = "matches" if r["role"] == r["nearestTrueRole"] else "WRONG"
                lines.append(
                    f"- at {r['t']:.1f} s: {r['role']} ({r['posture']}) at {r['position']}: nearest true {r['nearestTrue']} ({r['nearestTrueRole']}) {r['distanceM']} m away, role {ok}"
                )
            lines.append("")
    return "\n".join(lines)


def check() -> None:
    wing = {"summaries": [{"apartmentId": "a", "detection": [{"kind": "Fall", "trueT": 1.0, "detectedT": None, "timeToDetectS": None}], "falseAlerts": 0}]}
    rec = {"frames": [{"t": t / 5, "people": [{"id": "r", "role": "Resident", "position": [1.0, 1.0]}], "objects": [{"id": "walker", "position": [2.0, 2.0]}]} for t in range(10)]}
    per = {
        "frames": [
            {
                "t": t / 5,
                "people": [{"role": "Staff", "position": [1.1, 1.0], "posture": "LyingOnFloor"}],
                "walker": {"position": [2.0, 2.0] if t < 5 else [3.0, 2.0]},
                "residentState": "LyingOnFloor" if t in (2, 3) else "Standing",
                "truthState": "Standing",
            }
            for t in range(10)
        ]
    }
    s = summarize(wing, rec, per, "a", [0.4])
    (a0, b0, st0), = s["falseFloor"]
    assert abs(a0 - 0.4) < 1e-9 and abs(b0 - 0.6) < 1e-9 and st0 == "LyingOnFloor", s["falseFloor"]
    assert s["walkerOff"] and s["walkerOff"][0][0] == 1.0, s["walkerOff"]
    assert s["roles"][0]["role"] == "Staff" and s["roles"][0]["nearestTrueRole"] == "Resident"
    assert "MISSED" in report({"x": {"a": s}}) and "WRONG" in report({"x": {"a": s}})
    print("check: OK")


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--run", action="append", default=[], help="NAME=DIR")
    ap.add_argument("--apartment", action="append", default=[])
    ap.add_argument("--at", action="append", default=[], help="APT:T, the people at time T")
    ap.add_argument("--out")
    ap.add_argument("--check", action="store_true")
    a = ap.parse_args()
    if a.check:
        check()
        return 0
    at: dict[str, list[float]] = {}
    for x in a.at:
        apt, t = x.split(":")
        at.setdefault(apt, []).append(float(t))
    runs: dict[str, dict[str, dict]] = {}
    for r in a.run:
        name, d = r.split("=", 1)
        runs[name] = {}
        for apt in a.apartment:
            runs[name][apt] = summarize(*load(Path(d), apt), apt, at.get(apt, []))
    text = totals_report({r.split("=", 1)[0]: totals(Path(r.split("=", 1)[1])) for r in a.run}) + "\n" + report(runs)
    if a.out:
        Path(a.out).write_text(text + "\n")
    print(text)
    return 0


if __name__ == "__main__":
    sys.exit(main())
