"""Ground truth for O1 and R1 on ARKitScenes 3DOD (Amendment 1 of
docs/results/recon_eval_preregistration.md). Internal, non-commercial diagnostic only.

  python -I gt_arkit.py extract --annotation <id>_3dod_annotation.json --manifest MANIFEST.json --scan ID --out DIR
  python -I gt_arkit.py all --annotations DIR --metadata metadata.csv --manifests runs/recon/arkitscenes --out DIR [--runs runs/recon/arkitscenes]

(--runs: a scan whose run holds gt/keyframes/excluded.json is left out under that file's reason.)

The boxes as the official loader reads them (github.com/apple/ARKitScenes at ARKIT_COMMIT,
threedod/benchmark_scripts/utils/tenFpsDataLoader.py extract_gt, box_utils.compute_box_3d):

    for delimiter in [" ", "-", "/"]: l = l.replace(delimiter, "_")
    if l not in class_names: print("unknown category: %s" % l); continue
    rotmat = np.array(data["segments"]["obbAligned"]["normalizedAxes"]).reshape(3, 3)
    center = ...["obbAligned"]["centroid"]; size = ...["obbAligned"]["axesLengths"]
    box3d = compute_box_3d(size.reshape(3).tolist(), center, rotmat)
        # l, h, w = [i / 2 for i in size]; corners_3d = np.dot(np.transpose(rotmat), [x;y;z] corners) + center

in the scan's world, moved into the evaluation frame by the manifest's T_eval_from_dataset. A
box's footprint is the convex hull of its 8 corners projected on the floor, its vertical extent
that of its corners (boxes.obb_box). The class mapping is Amendment 1's, frozen (KIND_OF_LABEL);
every other loader class has no product kind. R1's label: a scan is a bathroom if its
annotation holds a toilet or a bathtub box. A scan whose manifest's pose check is over 2 cm
median is left out and named, as is a scan without a manifest.

Also per box, for A2.2 (the size priors on true boxes): its two horizontal sides (the
axesLengths of the two box axes farthest from vertical in the evaluation frame) and its
vertical extent.
"""
from __future__ import annotations

import argparse
import csv
import hashlib
import json
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import numpy as np  # noqa: E402

import boxes  # noqa: E402
import manifest as mf  # noqa: E402

FORMAT = "vigil-recon-gt/1"
ARKIT_REPO = "https://github.com/apple/ARKitScenes"
ARKIT_COMMIT = "474aaa83d7b1c9080619d8485de2d7c885c01fc5"
# threedod/benchmark_scripts/utils/taxonomy.py class_names
CLASS_NAMES = ["cabinet", "refrigerator", "shelf", "stove", "bed", "sink", "washer", "toilet", "bathtub", "oven",
               "dishwasher", "fireplace", "stool", "chair", "table", "tv_monitor", "sofa"]
# Amendment 1, frozen: ARKitScenes label -> product kind; every other class "no product kind".
KIND_OF_LABEL = {"toilet": "Toilet", "sink": "Sink", "bed": "Bed", "sofa": "Sofa", "table": "Table", "chair": "chair"}
BATHROOM_LABELS = {"toilet", "bathtub"}
POSE_CHECK_MAX_M = 0.02


def normalize(label: str) -> str:
    for delimiter in (" ", "-", "/"):
        label = label.replace(delimiter, "_")
    return label


def compute_box_3d(size, center, rotmat) -> np.ndarray:
    """box_utils.compute_box_3d, line for line."""
    l, h, w = [i / 2 for i in size]
    x_corners = [l, l, -l, -l, l, l, -l, -l]
    y_corners = [h, -h, -h, h, h, -h, -h, h]
    z_corners = [w, w, w, w, -w, -w, -w, -w]
    c = np.dot(np.transpose(rotmat), np.vstack([x_corners, y_corners, z_corners]))
    return (c + np.reshape(center, (3, 1))).T


def read_boxes(ann: dict) -> tuple[list[dict], list[str]]:
    """(boxes in the scan's world, labels the loader skips)."""
    out, unknown = [], []
    for d in ann.get("data", []):
        lab = normalize(d["label"])
        if lab not in CLASS_NAMES:
            unknown.append(d["label"])
            continue
        o = d["segments"]["obbAligned"]
        R = np.array(o["normalizedAxes"], float).reshape(3, 3)
        size = np.array(o["axesLengths"], float).reshape(3)
        out.append({"uid": d["uid"], "label": lab, "R": R, "size": size,
                    "corners": compute_box_3d(size.tolist(), np.array(o["centroid"], float), R)})
    return out, unknown


def sides_and_height(R: np.ndarray, size: np.ndarray, T: np.ndarray, corners_eval: np.ndarray) -> dict:
    """The two horizontal sides (the axes farthest from vertical in the evaluation frame), and the
    vertical extent; with how vertical the remaining axis is (1: exactly)."""
    axes = (T[:3, :3] @ R.T).T  # rows: the box's axes (R's rows) in the evaluation frame
    up = np.abs(axes[:, 2])
    k = int(np.argmax(up))
    s = sorted((float(size[i]) for i in range(3) if i != k), reverse=True)
    return {"long": s[0], "short": s[1], "height": float(corners_eval[:, 2].max() - corners_eval[:, 2].min()), "vertical_axis_cos": float(up[k])}


def scan_gt(ann: dict, man: dict | None, scan: str) -> dict:
    raw, unknown = read_boxes(ann)
    labels = [b["label"] for b in raw]
    out = {"format": FORMAT, "dataset": "arkitscenes", "scene": scan, "internal": True, "skipped_by_annotator": ann.get("skipped"),
           "bathroom": any(lab in BATHROOM_LABELS for lab in labels), "unknown_labels": unknown,
           "classes_found": {lab: labels.count(lab) for lab in sorted(set(labels))}}
    if man is None:
        return {**out, "left_out": "no manifest", "instances": []}
    pose = man.get("poseCheckMedianM")
    out["pose_check_median_m"] = pose
    if pose is None or pose > POSE_CHECK_MAX_M:
        return {**out, "left_out": f"pose check {pose} m median, over {POSE_CHECK_MAX_M}" if pose is not None else "no pose check", "instances": []}
    T = man["T_eval_from_dataset"]
    inst = []
    for b in raw:
        c = b["corners"] @ T[:3, :3].T + T[:3, 3]
        inst.append({"id": b["uid"], "class": b["label"], "kind": KIND_OF_LABEL.get(b["label"]),
                     "no_product_kind": b["label"] not in KIND_OF_LABEL, "box": boxes.obb_box(c),
                     "corners": c.tolist(), **sides_and_height(b["R"], b["size"], T, c)})
    return {**out, "left_out": None, "T_eval_from_dataset": T.tolist(), "instances": inst}


def sha256(path: Path) -> str:
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()


def cmd_extract(args) -> int:
    man = mf.load(args.manifest) if args.manifest and Path(args.manifest).exists() else None
    gt = scan_gt(json.loads(Path(args.annotation).read_text()), man, args.scan)
    gt["sources"] = {"annotation": args.annotation, "annotation_sha256": sha256(Path(args.annotation)),
                     "manifest": args.manifest if man else None, "loader": f"{ARKIT_REPO} {ARKIT_COMMIT}"}
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    (out / "gt.json").write_text(json.dumps(gt, indent=1))
    return 0


def validation_ids(metadata: Path) -> list[str]:
    with open(metadata, newline="") as f:
        return sorted((r["video_id"] for r in csv.DictReader(f) if r["fold"] == "Validation"), key=int)


def cmd_all(args) -> int:
    ids = validation_ids(Path(args.metadata))
    summary = {"scans": len(ids), "left_out": {}, "bathroom_scans": 0, "kind_counts": {}, "class_counts": {}, "unknown_labels": {}}
    for scan in ids:
        ann = Path(args.annotations) / f"{scan}_3dod_annotation.json"
        man = Path(args.manifests) / scan / "manifest.json"
        cmd_extract(argparse.Namespace(annotation=str(ann), manifest=str(man), scan=scan, out=str(Path(args.out) / scan)))
        gt_path = Path(args.out) / scan / "gt.json"
        gt = json.loads(gt_path.read_text())
        excluded = Path(args.runs) / scan / "gt" / "keyframes" / "excluded.json" if args.runs else None
        if excluded is not None and excluded.exists():
            # The run's own exclusion names the scan (RECON-EVAL's excluded.json); the ground truth's reason is kept beside it.
            gt["left_out_by_ground_truth"] = gt["left_out"]
            gt["left_out"] = "excluded.json: " + json.dumps(json.loads(excluded.read_text()), sort_keys=True)
            gt["instances"] = []
            gt_path.write_text(json.dumps(gt, indent=1))
        summary["bathroom_scans"] += gt["bathroom"]
        if gt["left_out"]:
            summary["left_out"][scan] = gt["left_out"]
        for c, n in gt["classes_found"].items():
            summary["class_counts"][c] = summary["class_counts"].get(c, 0) + n
            k = KIND_OF_LABEL.get(c)
            if k:
                summary["kind_counts"][k] = summary["kind_counts"].get(k, 0) + n
        for u in gt["unknown_labels"]:
            summary["unknown_labels"][u] = summary["unknown_labels"].get(u, 0) + 1
    (Path(args.out) / "summary.json").write_text(json.dumps(summary, indent=1))
    print(json.dumps({k: (v if not isinstance(v, dict) or k != "left_out" else len(v)) for k, v in summary.items()}))
    return 0


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    e = sub.add_parser("extract")
    e.add_argument("--annotation", required=True)
    e.add_argument("--manifest", default="")
    e.add_argument("--scan", required=True)
    e.add_argument("--out", required=True)
    a_ = sub.add_parser("all")
    a_.add_argument("--annotations", required=True)
    a_.add_argument("--metadata", required=True)
    a_.add_argument("--manifests", required=True)
    a_.add_argument("--out", required=True)
    a_.add_argument("--runs", default="", help="the product's runs (<runs>/<scan>/gt/keyframes/excluded.json names a scan left out)")
    a = ap.parse_args(argv)
    return {"extract": cmd_extract, "all": cmd_all}[a.cmd](a)


if __name__ == "__main__":
    sys.exit(main())
