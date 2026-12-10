"""A2.2: the product's size priors on the true boxes (Amendment 2 of
docs/results/recon_eval_preregistration.md). Reported, not gated. Internal diagnostic.

  python -I classify_truth.py --bin vigil_recon_eval --arkit-gt DIR [--replica-gt DIR] --out OUT.json

Every ground-truth box goes through `classify::classify(long, short, Some(Height::Measured(h)),
room)` unchanged, by RECON-EVAL's `vigil_recon_eval --classify BOXES.json` (one product
binary; input [{long, short, height, room}], output [{kind, score, alternative}] in order):

- ARKitScenes: every box of every Validation scan (gt_arkit.py): long and short its two
  horizontal sides, h its vertical extent, room None; for the boxes of a bathroom scan (a
  toilet or bathtub box) again with room Bathroom. A scan left out of O1 for its pose check
  (or without a manifest) has no evaluation frame: its boxes are measured in the scan's own
  world, whose z is up (ARKitScenes' obbAligned boxes turn about it), and they are counted
  separately (`world_frame_boxes`);
- Replica: every instance of a class the frozen table maps (gt_replica.py), its box's sides
  and vertical extent, room None.

Reported: the confusion matrix from true class to product kind; the share of true toilets,
sinks and beds named correctly; which other objects are called a Toilet or a Sink. Beside it, an
UNGATED row approved by RECON-EVAL: h = the box's top above the floor (the product measures an
item's height so), for the boxes that have an evaluation frame.
"""
from __future__ import annotations

import argparse
import json
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import numpy as np  # noqa: E402

import gt_arkit  # noqa: E402
import gt_replica  # noqa: E402

CHECKED = {"toilet": "Toilet", "sink": "Sink", "bed": "Bed"}


def arkit_boxes(gt_dir: Path, annotations: Path | None) -> list[dict]:
    rows = []
    for g in sorted(gt_dir.glob("*/gt.json")):
        gt = json.loads(g.read_text())
        scan = gt["scene"]
        if gt["instances"]:
            for i in gt["instances"]:
                rows.append({"dataset": "arkitscenes", "scan": scan, "class": i["class"], "bathroom_scan": gt["bathroom"],
                             "long": i["long"], "short": i["short"], "height": i["height"], "frame": "evaluation",
                             "top": i["box"]["z"][1]})
        elif annotations is not None:
            ann = json.loads((annotations / f"{scan}_3dod_annotation.json").read_text())
            raw, _ = gt_arkit.read_boxes(ann)
            for b in raw:
                s = gt_arkit.sides_and_height(b["R"], b["size"], np.eye(4), b["corners"])
                rows.append({"dataset": "arkitscenes", "scan": scan, "class": b["label"], "bathroom_scan": gt["bathroom"],
                             "long": s["long"], "short": s["short"], "height": s["height"], "frame": "scan world (z up)"})
    return rows


def replica_boxes(gt_dir: Path) -> list[dict]:
    rows = []
    for g in sorted(gt_dir.glob("*/gt/gt.json")):
        gt = json.loads(g.read_text())
        for i in gt["instances"]:
            if i["class"] in gt_replica.KIND_OF_CLASS:
                b = i["box"]
                rows.append({"dataset": "replica", "scan": gt["scene"], "class": i["class"], "bathroom_scan": False,
                             "long": b["size"][0], "short": b["size"][1], "height": b["z"][1] - b["z"][0], "frame": "evaluation",
                             "top": b["z"][1]})
    return rows


def run_classifier(binary: str | list[str], boxes: list[dict]) -> list[dict]:
    cmd = [binary] if isinstance(binary, str) else list(binary)
    with tempfile.NamedTemporaryFile("w", suffix=".json", delete=False) as f:
        json.dump([{"long": b["long"], "short": b["short"], "height": b["height"], "room": b.get("room")} for b in boxes], f)
        path = f.name
    try:
        r = subprocess.run(cmd + ["--classify", path], capture_output=True, text=True, check=True)
    finally:
        Path(path).unlink()
    out = json.loads(r.stdout)
    if len(out) != len(boxes):
        raise SystemExit(f"--classify returned {len(out)} answers for {len(boxes)} boxes")
    return out


def confusion(rows: list[dict]) -> dict:
    table: dict[str, dict[str, int]] = {}
    for r in rows:
        table.setdefault(r["class"], {})
        table[r["class"]][r["kind"]] = table[r["class"]].get(r["kind"], 0) + 1
    return {c: dict(sorted(v.items(), key=lambda kv: -kv[1])) for c, v in sorted(table.items())}


def summarise(rows: list[dict]) -> dict:
    out = {"boxes": len(rows), "confusion": confusion(rows), "named_correctly": {}, "called": {}}
    for cls, kind in CHECKED.items():
        mine = [r for r in rows if r["class"] == cls]
        q = {k: [round(float(v), 3) for v in np.quantile([r[k] for r in mine], [0.1, 0.5, 0.9])] for k in ("long", "short", "height")} if mine else None
        out["named_correctly"][cls] = {"boxes": len(mine), "share": (sum(r["kind"] == kind for r in mine) / len(mine)) if mine else None,
                                       "size_p10_p50_p90_m": q}
    for kind in ("Toilet", "Sink"):
        others = [r for r in rows if r["kind"] == kind and CHECKED.get(r["class"]) != kind]
        out["called"][kind] = confusion(others)
    return out


def top_rows(rows: list[dict]) -> list[dict]:
    """Ungated variant (approved by RECON-EVAL): height = the box's top above the floor in the
    evaluation frame, the product's own height definition; only boxes with an evaluation frame."""
    return [{**r, "height": r["top"]} for r in rows if r.get("top") is not None]


def classify_all(binary: str, arkit: list[dict], replica: list[dict]) -> dict:
    res = {}
    for name, rows, room in (("arkitscenes, room None", arkit, None),
                             ("arkitscenes bathroom scans, room Bathroom", [r for r in arkit if r["bathroom_scan"]], "Bathroom"),
                             ("replica, room None", replica, None),
                             ("UNGATED top above floor: arkitscenes, room None", top_rows(arkit), None),
                             ("UNGATED top above floor: arkitscenes bathroom scans, room Bathroom", top_rows([r for r in arkit if r["bathroom_scan"]]), "Bathroom"),
                             ("UNGATED top above floor: replica, room None", top_rows(replica), None)):
        inp = [{**r, "room": room} for r in rows]
        ans = run_classifier(binary, inp) if inp else []
        done = [{**r, **a} for r, a in zip(inp, ans)]
        res[name] = {**summarise(done), "world_frame_boxes": sum(r["frame"] != "evaluation" for r in done)}
    return res


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--bin", required=True)
    ap.add_argument("--arkit-gt", required=True)
    ap.add_argument("--annotations", default="", help="the 3DOD annotations, for scans left out of O1")
    ap.add_argument("--replica-gt", default="")
    ap.add_argument("--out", required=True)
    a = ap.parse_args(argv)
    arkit = arkit_boxes(Path(a.arkit_gt), Path(a.annotations) if a.annotations else None)
    replica = replica_boxes(Path(a.replica_gt)) if a.replica_gt else []
    out = {"internal": True, "gated": False, "results": classify_all(a.bin, arkit, replica)}
    Path(a.out).write_text(json.dumps(out, indent=1))
    print(json.dumps({k: {"boxes": v["boxes"], "named_correctly": v["named_correctly"]} for k, v in out["results"].items()}, indent=1))
    return 0


if __name__ == "__main__":
    sys.exit(main())
