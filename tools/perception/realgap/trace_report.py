"""Per-sequence reading of a UR Fall perceiver trace (vigil_perception_eval --real-trace).

Each trace line is one 5 Hz perceiver step: the dataset's label (-1 not lying,
0 falling, 1 lying), the people the perceiver reported (track, role, posture,
posture confidence, area in camera pixels) and the resident state. UR Fall
shows one person, so every reported person beyond one is a false person.

Per sequence (and pooled), by label:
- people reported per step (mean, max), and steps with more than one;
- "floor said": any reported person with an on-the-floor posture
  (LyingOnFloor, SittingOnFloor) at confidence >= 0.5, the frame rule of
  vigil_perception_eval's UR Fall row, here on the perceiver's people;
- the largest person's posture (the likeliest to be the real one);
- roles (Resident, Staff, ...) and the resident state's counts;
- the first step whose resident state is on the floor, against the first lying step.

    python -I trace_report.py TRACE.jsonl --out-json OUT.json --out-md OUT.md
Read a split side only (split.py filter) unless the whole set is meant.
"""

import argparse
import json
import sys
from collections import Counter
from pathlib import Path

FLOOR_POSTURES = {"LyingOnFloor", "SittingOnFloor"}
FLOOR_STATES = {"LyingOnFloor", "SittingOnFloor"}
CONF_MIN = 0.5
LABELS = {-1: "not lying", 0: "falling", 1: "lying"}


def floor_said(people: list[dict]) -> bool:
    return any(p["posture"] in FLOOR_POSTURES and p["confidence"] >= CONF_MIN for p in people)


def largest(people: list[dict]) -> dict | None:
    return max(people, key=lambda p: p["area_px"]) if people else None


def summarise(steps: list[dict]) -> dict:
    """One sequence's (or a pool's) steps -> the counts above."""
    by = {}
    for lab, name in LABELS.items():
        s = [x for x in steps if x["label"] == lab]
        n = len(s)
        people = [len(x["people"]) for x in s]
        big = Counter((largest(x["people"]) or {"posture": "none"})["posture"] for x in s)
        by[name] = {
            "steps": n,
            "people_mean": sum(people) / n if n else None,
            "people_max": max(people) if n else None,
            "steps_more_than_one": sum(1 for k in people if k > 1),
            "steps_none": sum(1 for k in people if k == 0),
            "floor_said": sum(1 for x in s if floor_said(x["people"])),
            "largest_posture": dict(sorted(big.items())),
            "resident_state": dict(sorted(Counter(x["resident_state"] for x in s).items())),
        }
    roles = Counter(p["role"] for x in steps for p in x["people"])
    t_lying = next((x["t"] for x in steps if x["label"] == 1), None)
    t_floor = next((x["t"] for x in steps if x["resident_state"] in FLOOR_STATES), None)
    return {"by_label": by, "roles": dict(sorted(roles.items())), "first_lying_t": t_lying, "first_floor_state_t": t_floor}


def read_trace(path: Path) -> dict[str, list[dict]]:
    seqs: dict[str, list[dict]] = {}
    for line in path.read_text().splitlines():
        if line.strip():
            x = json.loads(line)
            seqs.setdefault(x["sequence"], []).append(x)
    for v in seqs.values():
        v.sort(key=lambda x: x["frame"])
    return seqs


def report(seqs: dict[str, list[dict]]) -> dict:
    per = {k: summarise(v) for k, v in sorted(seqs.items())}
    pooled = summarise([x for v in seqs.values() for x in v])
    pooled.pop("first_lying_t")
    pooled.pop("first_floor_state_t")
    models = sorted({x.get("model_sha256", "") for v in seqs.values() for x in v})
    return {"sequences": per, "pooled": pooled, "models": models}


def fmt(x, nd=2):
    return "–" if x is None else (f"{x:.{nd}f}" if isinstance(x, float) else str(x))


def markdown(r: dict) -> str:
    out = ["| sequence | steps not lying / lying | people per step, not lying (mean, max) | lying | floor said, not lying | floor said, lying | largest person's posture, lying | resident state, lying | roles | first lying (s) | first floor state (s) |", "|" + "---|" * 11]
    rows = list(r["sequences"].items()) + [("pooled", r["pooled"])]
    for name, s in rows:
        a, b = s["by_label"]["not lying"], s["by_label"]["lying"]
        top = lambda d: ", ".join(f"{k} {v}" for k, v in sorted(d.items(), key=lambda kv: -kv[1])[:3])
        out.append(
            f"| {name} | {a['steps']} / {b['steps']} | {fmt(a['people_mean'])}, {fmt(a['people_max'])} | {fmt(b['people_mean'])}, {fmt(b['people_max'])} "
            f"| {a['floor_said']} of {a['steps']} | {b['floor_said']} of {b['steps']} | {top(b['largest_posture'])} | {top(b['resident_state'])} "
            f"| {top(s['roles'])} | {fmt(s.get('first_lying_t'))} | {fmt(s.get('first_floor_state_t'))} |"
        )
    return "\n".join(out) + "\n"


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("trace", type=Path)
    ap.add_argument("--out-json", type=Path, required=True)
    ap.add_argument("--out-md", type=Path, required=True)
    a = ap.parse_args(argv)
    r = report(read_trace(a.trace))
    a.out_json.write_text(json.dumps(r, indent=1) + "\n")
    a.out_md.write_text(markdown(r))
    print(f"{len(r['sequences'])} sequences -> {a.out_json}, {a.out_md}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
