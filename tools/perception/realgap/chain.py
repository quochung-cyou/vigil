"""What a perfect frame answer could reach on UR Fall: the product's state chain on the labels.

UR Fall's fall sequences end soon after the fall, so the 5 Hz state chain may
run out of frames before it can confirm the floor. This replays, on each
sequence's own steps (every STEP-th frame, as vigil_perception_eval and
vigil_realdata step it), the chain an always-seen single person goes through
(vigil-perception-lab realdata.rs `RuleChain`: the product's StateFilter at its
defaults, starting Standing, then the care engine's state debounce):
- a floor answer held FLOOR_CONFIRM_FRAMES steps on end becomes the floor state
  (state.rs `FLOOR_CONFIRM_FRAMES`);
- the care engine confirms a new state once it has held DEBOUNCE_S
  (vigil-care engine.rs `observe_state`, `CareConfig::part_e_registered().debounce_s`),
  and a confirmed floor state is the fall alarm;
- once on the floor the state stays there for these inputs (an upright answer
  cannot leave the floor without SittingOnFloor first, state.rs `floor_exit`).
A fall counts in the window from EARLY_S before the first lying frame to
DETECT_WINDOW_S after it (fall.rs), for the floor-state start (the published
"detected") and for the alarm.

Oracles (frame answers from the labels): `lying` says floor on label 1 only;
`falling` on labels 0 and 1. This is a re-statement of the Rust chain for
these two inputs, not the chain itself: its constants are pinned against the
Rust sources by its self-test, and vigil_realdata's rule-arm path (an arm
file whose boxes encode the answer) is the check of record.

    python -I chain.py --set DIR --out-json OUT.json --out-md OUT.md
"""

import argparse
import json
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import frames as fr  # noqa: E402

FPS = 30.0
STEP = 6
FLOOR_CONFIRM_FRAMES = 3
DEBOUNCE_S = 0.5
EARLY_S = 1.0
DETECT_WINDOW_S = 30.0


def run(times: list[float], floor: list[bool]) -> tuple[float | None, float | None]:
    """(floor-state start, alarm) times for one sequence's steps."""
    state_floor, run_len, state_t, alarm = False, 0, None, None
    cand_t = None
    for t, f in zip(times, floor):
        if not state_floor:
            run_len = run_len + 1 if f else 0
            if run_len >= FLOOR_CONFIRM_FRAMES:
                state_floor, state_t = True, t
        # Care engine: the candidate starts when the state first differs from the confirmed one.
        if state_floor and alarm is None:
            if cand_t is None:
                cand_t = t
            elif t - cand_t >= DEBOUNCE_S - 1e-6:
                alarm = t
    return state_t, alarm


def in_window(t: float | None, fall_t: float) -> bool:
    return t is not None and fall_t - EARLY_S <= t <= fall_t + DETECT_WINDOW_S


def sequence_rows(s: "fr.RealSet") -> list[dict]:
    out = []
    for name, idx in s.sequences().items():
        rows = [s.rows[i] for i in idx]
        steps = rows[::STEP]
        times = [r["frame"] / FPS for r in steps]
        first_lying = next((r["frame"] / FPS for r in rows if r["label"] == 1), None)
        last_t = rows[-1]["frame"] / FPS
        rec = {"sequence": name, "steps": len(steps), "first_lying_s": first_lying, "lying_footage_s": None if first_lying is None else last_t - first_lying + 1 / FPS}
        for arm, says in (("lying", lambda r: r["label"] == 1), ("falling", lambda r: r["label"] >= 0)):
            st, al = run(times, [says(r) for r in steps])
            rec[arm] = {"floor_state_s": st, "alarm_s": al, "detected": first_lying is not None and in_window(st, first_lying), "alarmed": first_lying is not None and in_window(al, first_lying)}
        out.append(rec)
    return out


def markdown(rows: list[dict]) -> str:
    f = lambda x: "–" if x is None else f"{x:.2f}"
    lines = ["| sequence | steps | first lying (s) | lying footage (s) | oracle 'lying': floor state / alarm (s) | detected / alarmed | oracle 'falling': floor state / alarm (s) | detected / alarmed |", "|---|---|---|---|---|---|---|---|"]
    for r in rows:
        a, b = r["lying"], r["falling"]
        yn = lambda x: "yes" if x else "no"
        lines.append(f"| {r['sequence']} | {r['steps']} | {f(r['first_lying_s'])} | {f(r['lying_footage_s'])} | {f(a['floor_state_s'])} / {f(a['alarm_s'])} | {yn(a['detected'])} / {yn(a['alarmed'])} | {f(b['floor_state_s'])} / {f(b['alarm_s'])} | {yn(b['detected'])} / {yn(b['alarmed'])} |")
    n = len(rows)
    for arm in ("lying", "falling"):
        lines.append(f"\nOracle '{arm}': floor state in the window in {sum(r[arm]['detected'] for r in rows)} of {n}; alarm in the window in {sum(r[arm]['alarmed'] for r in rows)} of {n}.")
    return "\n".join(lines) + "\n"


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--set", type=Path, required=True)
    ap.add_argument("--out-json", type=Path, required=True)
    ap.add_argument("--out-md", type=Path, required=True)
    a = ap.parse_args(argv)
    rows = sequence_rows(fr.RealSet(a.set))
    a.out_json.write_text(json.dumps(rows, indent=1) + "\n")
    a.out_md.write_text(markdown(rows))
    print(markdown(rows))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
