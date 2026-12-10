"""Where a frame's floor answer goes wrong: false people, the real person missed, or their posture.

Inputs: infer.py's raw heads on a real set's steps, fg.py's change masks on the
same frames, and the set's labels. On the stride-4 grid:
- the real person's cells: cells at least FG_CELL of whose pixels changed;
- person regions: 4-connected regions of argmax = person, at least
  MIN_PERSON_CELLS cells (vigil-perception decode.rs `regions`, without its
  head and posture-family splits), each with the decoder's posture vote (the
  summed posture softmax over its cells, argmax; confidence = that sum / cells);
- a region is the real person's if at least OVERLAP of its cells lie within one
  cell of the real person's cells, else it is a false person;
- floor said: any region with an on-the-floor vote at confidence >= 0.5
  (the frame rule of the UR Fall row), split into by a false person and by
  the real person's region.

For each step the outcome of the frame rule against the label (lying = 1,
not lying = -1, falling = 0 not scored) is attributed:
- FP by a false person (whatever the real person did), else FP by the real person's posture;
- FN with the real person's cells not marked person (fewer than FOUND of
  them), else FN by their posture;
- empty steps (no one in view) are counted apart.

The same counts on a rendered split (`--sim`) use its true person pixels
instead of the change masks, so the network's behaviour on its own domain is
the reference.

    python -I attrib.py --infer X.npz --set DIR (--fg F.npz | --sim) [--c1 C1.json] --out-json OUT.json --out-md OUT.md

On a CAUCAFall set (its prepared.json, or a "subject" in its index rows) it
refuses to run without `--c1`, Amendment C1's complete and valid file whose
items prepared the set (c1.py `for_set`, RV.11). The labels it scores are the
ones the preparer wrote from C1; the output records C1's items sha256.
"""

import argparse
import json
import sys
from collections import Counter
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import c1 as c1mod  # noqa: E402
import fg as fgmod  # noqa: E402
import frames as fr  # noqa: E402
import numpy as np  # noqa: E402

MIN_PERSON_CELLS = 6  # decode.rs MIN_PERSON_CELLS
FG_CELL = 0.25
OVERLAP = 0.2
FOUND = 0.3
CONF = 0.5


def regions(lab: np.ndarray, cls: int, min_cells: int = MIN_PERSON_CELLS) -> list[np.ndarray]:
    """4-connected regions of `cls` (boolean masks on the grid), largest first."""
    comp, n = fgmod.components(lab == cls, eight=False)
    out = [comp == k for k in range(1, n + 1)]
    out = [r for r in out if r.sum() >= min_cells]
    return sorted(out, key=lambda r: -int(r.sum()))


def vote(post: np.ndarray, region: np.ndarray) -> tuple[int, float]:
    s = post[:, region].sum(axis=1)
    k = int(s.argmax())
    return k, float(s[k] / max(int(region.sum()), 1))


def frame_record(seg: np.ndarray, post: np.ndarray, truth_cells: np.ndarray) -> dict:
    """One frame: the network's regions against the real person's cells (GRID_H x GRID_W bool)."""
    lab = seg.argmax(0)
    near = fgmod._dilate(truth_cells)
    regs = regions(lab, fr.SEG_PERSON)
    people = []
    for r in regs:
        k, c = vote(post, r)
        real = truth_cells.any() and (r & near).sum() >= OVERLAP * r.sum()
        people.append({"cells": int(r.sum()), "posture": fr.POSTURES[k], "conf": c, "real": bool(real), "floor": k in fr.FLOOR and c >= CONF})
    n_truth = int(truth_cells.sum())
    marked = int((truth_cells & (lab == fr.SEG_PERSON)).sum())
    classes = Counter(int(c) for c in lab[truth_cells])
    real_cells = truth_cells & (lab == fr.SEG_PERSON)
    real_vote = vote(post, real_cells) if real_cells.any() else (None, 0.0)
    return {
        "in_view": n_truth > 0,
        "truth_cells": n_truth,
        "found_share": marked / n_truth if n_truth else None,
        "truth_classes": {fr.SEG_V2[c]: v for c, v in sorted(classes.items())},
        "real_posture": fr.POSTURES[real_vote[0]] if real_vote[0] is not None else None,
        "real_posture_conf": real_vote[1],
        "people": people,
        "false_people": sum(1 for p in people if not p["real"]),
        "false_cells": int(((lab == fr.SEG_PERSON) & ~near).sum()),
        "floor_by_false": any(p["floor"] for p in people if not p["real"]),
        "floor_by_real": any(p["floor"] for p in people if p["real"]),
    }


def outcome(rec: dict, label: int) -> str:
    said = rec["floor_by_false"] or rec["floor_by_real"]
    if label == 0:
        return "not scored"
    if label == -1:
        if not said:
            return "TN"
        return "FP, false person" if rec["floor_by_false"] else "FP, real person's posture"
    if said:
        return "TP" if rec["floor_by_real"] else "TP only by a false person"
    if not rec["in_view"] or (rec["found_share"] or 0) < FOUND:
        return "FN, real person not marked"
    return "FN, real person's posture"


def summarise(recs: list[dict]) -> dict:
    n = len(recs)
    if n == 0:
        return {"steps": 0}
    view = [r for r in recs if r["in_view"]]
    empty = [r for r in recs if not r["in_view"]]
    mean = lambda xs: (sum(xs) / len(xs)) if xs else None
    return {
        "steps": n,
        "empty_steps": len(empty),
        "false_people_per_empty_step": mean([r["false_people"] for r in empty]),
        "floor_said_on_empty_steps": sum(1 for r in empty if r["floor_by_false"]),
        "false_people_per_step": mean([r["false_people"] for r in recs]),
        "false_cells_per_step": mean([r["false_cells"] for r in recs]),
        "found_share_mean": mean([r["found_share"] for r in view]),
        "found_steps": sum(1 for r in view if (r["found_share"] or 0) >= FOUND),
        "in_view_steps": len(view),
        "truth_class_share": {k: v / max(1, sum(sum(r["truth_classes"].values()) for r in view)) for k, v in sorted(sum((Counter(r["truth_classes"]) for r in view), Counter()).items())},
        "real_posture": dict(Counter(r["real_posture"] or "none" for r in view)),
        "outcomes": dict(Counter(r["outcome"] for r in recs)),
    }


box_mask = fr.box_mask  # the label boxes' pixels, shared with imstats.py's box clip


def real_records(z, s: "fr.RealSet", fg_path: Path | None) -> list[dict]:
    """Steps of a real set against its person truth: the index rows' own "boxes" where
    the set is labelled (a person's box holds background too, so the found share is a
    lower bound there), else fg.py's change masks."""
    by = {}
    if fg_path is not None:
        fidx, fmask = fgmod.load(fg_path)
        by = {int(i): m for i, m in zip(fidx, fmask)}
    recs = []
    for k, i in enumerate(z["index"]):
        i = int(i)
        row = s.rows[i]
        if "boxes" in row:
            person = box_mask(row["boxes"])
        elif i in by:
            person = by[i]
        else:
            raise SystemExit(f"frame {i} has neither boxes nor a change mask")
        truth = fr.to_grid(person) >= FG_CELL
        rec = frame_record(z["seg"][k].astype(np.float32), z["posture"][k].astype(np.float32), truth)
        rec.update(sequence=row["sequence"], frame=row["frame"], label=row["label"])
        rec["outcome"] = outcome(rec, row["label"])
        recs.append(rec)
    return recs


def sim_records(z, s: "fr.SimSplit") -> list[dict]:
    recs = []
    for k, i in enumerate(z["index"]):
        i = int(i)
        truth = fr.to_grid(np.asarray(s.seg[i]) == fr.SEG_PERSON) >= FG_CELL
        rec = frame_record(z["seg"][k].astype(np.float32), z["posture"][k].astype(np.float32), truth)
        # On the floor, as the frame rule counts it (LyingOnFloor or SittingOnFloor).
        lying = any(p["posture"] in ("LyingOnFloor", "SittingOnFloor") for p in s.meta[i].get("people", []))
        rec.update(sequence="sim", frame=i, label=1 if lying else -1)
        rec["outcome"] = outcome(rec, rec["label"])
        recs.append(rec)
    return recs


def report(recs: list[dict]) -> dict:
    seqs = sorted({r["sequence"] for r in recs})
    out = {"per_sequence": {}, "pooled": {}}
    for name in seqs + ["pooled"]:
        rs = [r for r in recs if name == "pooled" or r["sequence"] == name]
        out["per_sequence" if name != "pooled" else "pooled"][name] = {
            "all": summarise(rs),
            "not lying": summarise([r for r in rs if r["label"] == -1]),
            "lying": summarise([r for r in rs if r["label"] == 1]),
        }
    return out


def fmt(x, nd=2):
    return "–" if x is None else (f"{x:.{nd}f}" if isinstance(x, float) else str(x))


OUTCOMES = ["TN", "FP, false person", "FP, real person's posture", "TP", "TP only by a false person", "FN, real person not marked", "FN, real person's posture"]


def markdown(r: dict) -> str:
    lines = ["| sequence | steps (empty) | false people per step (empty steps) | real person: steps found / in view | real cells marked person (mean share) | " + " | ".join(OUTCOMES) + " |", "|" + "---|" * (5 + len(OUTCOMES))]
    rows = list(r["per_sequence"].items()) + list(r["pooled"].items())
    for name, s in rows:
        a = s["all"]
        oc = a.get("outcomes", {})
        lines.append(
            f"| {name} | {a['steps']} ({a['empty_steps']}) | {fmt(a['false_people_per_step'])} ({fmt(a['false_people_per_empty_step'])}) | {a['found_steps']} / {a['in_view_steps']} | {fmt(a['found_share_mean'])} | "
            + " | ".join(str(oc.get(o, 0)) for o in OUTCOMES)
            + " |"
        )
    p = list(r["pooled"].values())[0]
    lines += ["", "Classes the network gives the real person's cells (pooled, steps in view):", ""]
    lines += ["| label | " + " | ".join(fr.SEG_V2) + " |", "|" + "---|" * (1 + len(fr.SEG_V2))]
    for lab in ("not lying", "lying"):
        sh = p[lab].get("truth_class_share", {})
        lines.append(f"| {lab} | " + " | ".join(fmt(sh.get(c, 0.0)) for c in fr.SEG_V2) + " |")
    lines += ["", "Posture vote over the real person's person-marked cells (pooled, steps in view):", ""]
    for lab in ("not lying", "lying"):
        rp = p[lab].get("real_posture", {})
        lines.append(f"- {lab}: " + ", ".join(f"{k} {v}" for k, v in sorted(rp.items(), key=lambda kv: -kv[1])))
    return "\n".join(lines) + "\n"


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--infer", type=Path, required=True)
    ap.add_argument("--set", type=Path, required=True)
    ap.add_argument("--fg", type=Path)
    ap.add_argument("--sim", action="store_true")
    ap.add_argument("--out-json", type=Path, required=True)
    ap.add_argument("--out-md", type=Path, required=True)
    ap.add_argument("--records", type=Path, help="also write every step's record (JSON lines)")
    ap.add_argument("--c1", type=Path, help="Amendment C1's file (RV.11): required on a CAUCAFall set")
    a = ap.parse_args(argv)
    c1doc = c1mod.for_set(a.c1, a.set)
    z = fr.load_infer(a.infer)
    s = fr.open_set(a.set)
    if a.sim:
        recs = sim_records(z, s)
    else:
        recs = real_records(z, s, a.fg)  # boxes in the index rows, else --fg's masks
    r = report(recs)
    r["model_sha256"] = str(z["model_sha256"])
    if c1doc is not None:
        r["c1_items_sha256"] = c1doc["items_sha256"]
    a.out_json.write_text(json.dumps(r, indent=1) + "\n")
    a.out_md.write_text(markdown(r))
    if a.records:
        a.records.write_text("".join(json.dumps(x) + "\n" for x in recs))
    print(f"{len(recs)} steps -> {a.out_md}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
