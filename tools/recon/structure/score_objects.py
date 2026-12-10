"""O1: furniture and objects against the ground truth, exactly as pre-registered
(docs/results/recon_eval_preregistration.md, section 4 O1).

  python -I score_objects.py --scene NAME GT.json DETECTIONS.json ... [--scene ...] --out SCORES.json [--system ours|maskrcnn]

DETECTIONS is the product's site map (ours_sitemap.json, a vigil-sitemap/1 SiteMap) or the
baseline's boxes (maskrcnn_boxes.py, "vigil-recon-boxes/1"). The rules:

- boxes are yaw-rotated 3-D boxes: the product's plan-frame rectangles (MappedFurniture
  position, yawRad, sizeM[0..1]) from the floor to sizeM[2] (the measured height, or the kind's
  prior height where the camera did not measure it: what the product publishes); the ground
  truth's from gt_replica.py; 3-D IoU = footprint intersection x vertical overlap over the union
  (boxes.iou3d);
- per kind, detections of that kind from every scene, highest classifier score first (the
  product's kindScore), each matched to the unmatched ground truth of its kind in its scene with
  the highest IoU, a true positive when that IoU is at least 0.25 (and, reported, 0.5); a
  detection whose best ground truth is already matched is a false positive (VOC, as VoteNet's
  eval_det_cls does);
- per kind: precision and recall at the product's operating point (every published item), and
  VOC all-point AP (the PASCAL VOC 2010+ interpolation; VoteNet's voc_ap with use_07_metric=False);
- the kind confusion of class-agnostic matches at 0.25: every detection against every ground
  truth with a product kind or of the "no product kind" classes (bathtub, shower, cabinet),
  the same greedy rule ignoring kind; which kind each true instance got, or none;
- product kinds: Bed, Toilet, Sink, Plant, Sofa, Table, chair (DiningChair or Armchair),
  Nightstand, Wardrobe; a kind is gated only where the scenes hold at least 5 instances;
- pass: recall at 0.25 at least 0.6 Toilet, 0.5 Sink, 0.7 Bed, and precision at least 0.5 for
  each; Plant reported, never gated;
- baseline rule (compare): if the baseline's AP at 0.25 exceeds ours by 0.15 or more on Toilet,
  Sink or Plant, the recommendation is an appearance detector.
"""
from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import numpy as np  # noqa: E402

import boxes  # noqa: E402

KINDS = ["Bed", "Toilet", "Sink", "Plant", "Sofa", "Table", "chair", "Nightstand", "Wardrobe"]
# The product's FurnitureKind -> the evaluated kind (DiningChair and Armchair are both "chair").
EVAL_KIND = {"DiningChair": "chair", "Armchair": "chair"}
THRESHOLDS = (0.25, 0.5)
MIN_GATED = 5
GATE_RECALL = {"Toilet": 0.6, "Sink": 0.5, "Bed": 0.7}
GATE_PRECISION = 0.5
AP_MARGIN = 0.15
COMPARED = ("Toilet", "Sink", "Plant")
NO_KIND = "no product kind"


def eval_kind(k: str | None) -> str | None:
    return EVAL_KIND.get(k, k) if k else None


def detections_of(doc: dict) -> list[dict]:
    """[{kind, score, box}] from a SiteMap or a baseline boxes file."""
    if doc.get("format", "").startswith("vigil-sitemap/"):
        out = []
        for f in doc["furniture"]:
            it = f["item"]
            out.append({"id": it["id"], "kind": eval_kind(it["kind"]), "product_kind": it["kind"], "score": float(f["kindScore"]),
                        "height_measured": bool(f.get("heightMeasured", False)),
                        "box": {"centre": list(it["position"]), "size": [float(it["sizeM"][0]), float(it["sizeM"][1])],
                                "yaw": float(it["yawRad"]), "z": [0.0, float(it["sizeM"][2])]}})
        return out
    if doc.get("format") == "vigil-recon-boxes/1":
        return [{"id": b.get("id", str(i)), "kind": eval_kind(b["kind"]), "product_kind": b["kind"], "score": float(b["score"]), "box": b["box"]}
                for i, b in enumerate(doc["boxes"])]
    raise ValueError(f"unknown detections format {doc.get('format')!r}")


def truths_of(gt: dict) -> list[dict]:
    """Ground-truth instances that are scored: those with a product kind, and the 'no product kind' classes."""
    return [{"id": i["id"], "class": i["class"], "kind": i["kind"] if i["kind"] else NO_KIND, "box": i["box"]}
            for i in gt["instances"] if i["kind"] or i["no_product_kind"]]


def voc_ap(rec: np.ndarray, prec: np.ndarray) -> float:
    """All-point interpolated AP (VOC 2010+): area under the precision envelope."""
    mrec = np.concatenate([[0.0], rec, [1.0]])
    mpre = np.concatenate([[0.0], prec, [0.0]])
    for i in range(len(mpre) - 2, -1, -1):
        mpre[i] = max(mpre[i], mpre[i + 1])
    i = np.flatnonzero(mrec[1:] != mrec[:-1])
    return float(np.sum((mrec[i + 1] - mrec[i]) * mpre[i + 1]))


def greedy(dets: list[tuple], truths: dict, thr: float, same_kind: bool) -> tuple[list[bool], dict]:
    """dets: (scene, detection) sorted by score (high first); truths: scene -> list of truths.
    Returns per detection whether it is a true positive, and (scene, truth index) -> detection index."""
    used: dict[tuple, int] = {}
    tp = []
    for k, (scene, d) in enumerate(dets):
        cands = [(j, t) for j, t in enumerate(truths.get(scene, [])) if not same_kind or t["kind"] == d["kind"]]
        best, jbest = -1.0, None
        for j, t in cands:
            v = boxes.iou3d(d["box"], t["box"])
            if v > best:
                best, jbest = v, j
        if jbest is not None and best >= thr and (scene, jbest) not in used:
            used[(scene, jbest)] = k
            tp.append(True)
        else:
            tp.append(False)
    return tp, used


def ordered(dets_by_scene: dict, keep) -> list[tuple]:
    rows = [(s, d) for s, ds in dets_by_scene.items() for d in ds if keep(d)]
    # Highest score first; ties in scene and item order (a stable sort).
    return sorted(rows, key=lambda r: -r[1]["score"])


def per_kind(dets_by_scene: dict, truths_by_scene: dict) -> dict:
    out = {}
    for kind in KINDS:
        n_gt = sum(1 for ts in truths_by_scene.values() for t in ts if t["kind"] == kind)
        dets = ordered(dets_by_scene, lambda d: d["kind"] == kind)
        row = {"gt": n_gt, "detections": len(dets), "gated": n_gt >= MIN_GATED}
        for thr in THRESHOLDS:
            tp, _ = greedy(dets, truths_by_scene, thr, same_kind=True)
            ntp = int(sum(tp))
            ctp = np.cumsum(tp)
            cfp = np.cumsum([not x for x in tp])
            rec = ctp / n_gt if n_gt else np.zeros(len(tp))
            prec = ctp / np.maximum(ctp + cfp, 1)
            row[f"@{thr}"] = {
                "tp": ntp,
                "precision": ntp / len(dets) if dets else None,
                "recall": ntp / n_gt if n_gt else None,
                "ap": voc_ap(rec, prec) if n_gt else None,
            }
        out[kind] = row
    return out


def confusion(dets_by_scene: dict, truths_by_scene: dict, thr: float = 0.25) -> dict:
    """Class-agnostic: true kind (or 'no product kind') -> {detected kind or 'missed': count}."""
    dets = ordered(dets_by_scene, lambda d: True)
    _, used = greedy(dets, truths_by_scene, thr, same_kind=False)
    table: dict[str, dict[str, int]] = {}
    for scene, ts in truths_by_scene.items():
        for j, t in enumerate(ts):
            got = dets[used[(scene, j)]][1]["product_kind"] if (scene, j) in used else "missed"
            table.setdefault(t["kind"], {})
            table[t["kind"]][got] = table[t["kind"]].get(got, 0) + 1
    return table


def gate(kinds: dict) -> dict:
    out = {}
    for kind, need in GATE_RECALL.items():
        r = kinds[kind]
        a = r["@0.25"]
        if not r["gated"]:
            out[kind] = {"gated": False, "why": f"{r['gt']} ground-truth instances, fewer than {MIN_GATED}", "pass": None}
            continue
        ok_r = a["recall"] is not None and a["recall"] >= need
        ok_p = a["precision"] is not None and a["precision"] >= GATE_PRECISION
        out[kind] = {"gated": True, "recall": a["recall"], "precision": a["precision"], "need_recall": need,
                     "need_precision": GATE_PRECISION, "pass": bool(ok_r and ok_p)}
    out["Plant"] = {"gated": False, "why": "reported, never gated", "recall": kinds["Plant"]["@0.25"]["recall"],
                    "precision": kinds["Plant"]["@0.25"]["precision"]}
    return out


def compare(ours: dict, base: dict) -> dict:
    """The pre-registered baseline rule on AP at 0.25 (with each kind's ground-truth count beside it)."""
    out = {}
    for kind in COMPARED:
        a, b = ours[kind]["@0.25"]["ap"], base[kind]["@0.25"]["ap"]
        diff = None if a is None or b is None else b - a
        out[kind] = {"ours_ap": a, "baseline_ap": b, "baseline_minus_ours": diff, "gt": ours[kind]["gt"],
                     "triggers": diff is not None and diff >= AP_MARGIN}
    out["recommend_appearance_detector"] = any(v["triggers"] for k, v in out.items() if k in COMPARED)
    return out


def score(scenes: list[tuple[str, dict, dict]]) -> dict:
    truths = {s: truths_of(gt) for s, gt, _ in scenes}
    dets = {s: detections_of(doc) for s, _, doc in scenes}
    kinds = per_kind(dets, truths)
    return {"scenes": [s for s, _, _ in scenes], "kinds": kinds, "confusion@0.25": confusion(dets, truths), "gate": gate(kinds),
            "detections": {s: len(d) for s, d in dets.items()}, "truths": {s: len(t) for s, t in truths.items()}}


def from_templates(scans: list[str], gt_t: str, ours_t: str, base_t: str | None) -> tuple[list, list, dict]:
    """(ours, baseline) scene triples over the scans both systems ran on, and what was left out:
    scans the ground truth leaves out (gt.json "left_out") and scans a system has no output for."""
    ours, base, out = [], [], {"ground_truth": {}, "no_output": {}}
    for s in scans:
        gp = Path(gt_t.format(scan=s))
        gt = json.loads(gp.read_text())
        if gt.get("left_out"):
            out["ground_truth"][s] = gt["left_out"]
            continue
        op = Path(ours_t.format(scan=s))
        bp = Path(base_t.format(scan=s)) if base_t else None
        missing = [n for n, p in (("ours", op), ("baseline", bp)) if p is not None and not p.exists()]
        if missing:
            out["no_output"][s] = missing
            continue
        ours.append((s, str(gp), str(op)))
        if bp is not None:
            base.append((s, str(gp), str(bp)))
    return ours, base, out


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--scene", nargs=3, action="append", metavar=("NAME", "GT", "DETECTIONS"), default=[])
    ap.add_argument("--baseline", nargs=3, action="append", metavar=("NAME", "GT", "BOXES"), default=[])
    ap.add_argument("--scans-file", default="", help="scan names, one per line (with the templates)")
    ap.add_argument("--gt-template", default="", help="path with {scan}")
    ap.add_argument("--ours-template", default="")
    ap.add_argument("--baseline-template", default="")
    ap.add_argument("--label", default="")
    ap.add_argument("--note", action="append", default=[], metavar="KEY=VALUE", help="provenance recorded in the output (the binary and its sha256 ...)")
    ap.add_argument("--out", required=True)
    a = ap.parse_args(argv)
    left_out = None
    if a.scans_file:
        scans = [s.strip() for s in Path(a.scans_file).read_text().split() if s.strip()]
        a.scene, a.baseline, left_out = from_templates(scans, a.gt_template, a.ours_template, a.baseline_template or None)
    if not a.scene:
        ap.error("give --scene ... or --scans-file with the templates")
    load = lambda p: json.loads(Path(p).read_text())  # noqa: E731
    ours = score([(n, load(g), load(d)) for n, g, d in a.scene])
    out = {"internal": True, "label": a.label, "provenance": dict(n.split("=", 1) for n in a.note), "left_out": left_out, "ours": ours}
    if a.baseline:
        base = score([(n, load(g), load(d)) for n, g, d in a.baseline])
        out["baseline"] = base
        out["compare"] = compare(ours["kinds"], base["kinds"])
    Path(a.out).write_text(json.dumps(out, indent=1))
    print(json.dumps({"gate": ours["gate"], "compare": out.get("compare")}, indent=1))
    return 0


if __name__ == "__main__":
    sys.exit(main())
