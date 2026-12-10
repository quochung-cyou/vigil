"""S1 rooms: the product's room segmentation and ipa's on ipa's test maps, scored
as ipa scores them (docs/results/recon_eval_preregistration.md, section 4 S1).

  python -I ipa_rooms.py ours  --bin BIN --decoded DIR --out DIR [--occupied-max V]
      the product (vigil_recon_rooms) on every decoded map: OUT/labels/<map>.pgm, OUT/json/<map>.json
  python -I ipa_rooms.py score --decoded DIR --set NAME=DIR ... [--ours-json DIR] --out SCORES.json
      precision and recall of each label set against the ground truth
  python -I ipa_rooms.py table --scores SCORES.json [--official NAME=JSONL ...]
      the per-map table, the means, the gate, and the agreement with ipa's own C++

  python -I ipa_rooms.py ours ... --origin-rule largest-region
      Amendment 9's origin: the free pixel nearest the image centre within the largest
      4-connected free region [D], passed as the bin's --origin U,V, so the step sees exactly the
      same map with only the origin moved. runs.json records each plan's reachable share at both
      rules. (--origin-rule largest-region-masked is a diagnostic only, NOT the amendment's rule:
      it sets the free pixels outside that region to unknown, which changed the labels of 1 of
      98 seen plans per step whose origin does not move.)
  python -I ipa_rooms.py ours ... --origin-rule dock --dock-template ".../{name}/dock.json"
      the sim apartments: the origin at the dock (dock.json's startPixel, structure.rs's own
      search from the map origin's cell), passed as --origin U,V; runs.json records both pixels
      and the share of free floor reachable from the start pixel
  python -I ipa_rooms.py ours --map-template ".../{name}/robot/run/ours_occupancy.pgm" ...
      maps read in place instead of DECODED/<name>.pgm (Amendment 4's ARKitScenes one-room check,
      one_room.py: the robot rig's occupancy, with --origin-rule dock on one_room.py's starts)
  python -I ipa_rooms.py gt-check --decoded DIR [--names-file FILE]
      each ground truth against ipa's _gt_segmentation form (0/255 only, the map's size, a black
      border, white rooms); exit 1 if any fails
  python -I ipa_rooms.py same-labels --a DIR --b DIR [--names-file FILE]
      which label images differ between two runs (the equivalence check of the masking)
  python -I ipa_rooms.py select --scores SCORES.json [--sets a,b,c] [--keep morphological] [--margin 0.01]
      Amendment 7's method choice on training plans (mean of pooled P and R; keep within 0.01)

  ours and score take --names-file FILE for another map set drawn as ipa's maps are
  (Amendment 4: the CubiCasa5K test rasters); the table and the gate then use that set's own
  maps, and the gate is printed for every set that is not one of ipa's methods.

The metric, quoted from ipa's code (ipa_room_segmentation/common/src/
evaluation_segmentation.cpp at ipa_maps.IPA_COMMIT, EvaluationSegmentation::
computePrecisionRecall), and ported line for line below:

    cv::threshold(gt_map, bw_map, 250, 255, cv::THRESH_BINARY);
    groundTruthVectorCalculation(bw_map, gt_points_vector);
        // each white region: cv::floodFill(label_image, cv::Point(x,y), label_count, &rect, 0, 0, 8);
    // remove mini rooms from gt
        if (it->size() <= 100) gt_points_vector.erase(it);
    // get point sets for segmentation map
        const int label = segmented_map.at<int>(v,u);
        if (label != 0) seg_points_map[label].insert(cv::Point(u,v));
        ... if (it->second.size() > 100) seg_points_vector.push_back(it->second);
    // precision
    precision_micro = 0.;  // average of individual precisions
    precision_macro = 0.;  // pixel count of all overlap areas / pixel count of all found segment areas
        precision_micro += max_overlap / (double)seg_points_vector[v].size();
        precision_macro += max_overlap;
        pdenominator_macro += (double)seg_points_vector[v].size();
    precision_micro /= (double)seg_points_vector.size();
    precision_macro /= pdenominator_macro;
    // recall: the same over the ground-truth rooms, max over the segments
        recall_micro += max_overlap / (double)gt_points_vector[u].size();
        recall_macro += max_overlap; rdenominator_macro += (double)gt_points_vector[u].size();

ipa's names are the reverse of the usual ones: its "micro" is the mean of the
per-room ratios, its "macro" the pooled pixel ratio. Both are reported under
ipa's names.

Fixed before any scoring [D]:
- maps: all 40 of ipa's evaluation (ipa_maps.MAPS); the gate is the mean over
  the 40, the 20 plans' and the 20 furnished maps' means beside it;
- the gate's per-map value: the prereg says "macro average over the maps".
  Primary reading: ipa's precision_macro / recall_macro of each map, averaged
  over the maps; secondary: ipa's precision_micro / recall_micro, averaged over
  the maps. Both verdicts are reported; if they differ, that is said;
- a map where a method returns no segment of more than 100 pixels gets ipa's
  0/0 (NaN); a mean over maps is taken over all 40 with NaN counted as 0
  (a method that segments nothing scores nothing), and the NaN maps are named;
- the product's input: free >= 250 (ipa's own free), occupied <= 89 (ipa_maps.OCCUPIED_MAX,
  ROS map_server's reading), the rest unknown; reported beside it, ungated, the product with
  every non-free pixel occupied (--occupied-max 249, ipa's binary reading) to show what the
  choice moves;
- the product's published rectangles (ungated): each rectangle is the set of
  pixels whose centre lies inside it; rectangles may overlap, and the sets are
  scored by the same overlap rule (a pixel set per segment needs no label image).
"""
from __future__ import annotations

import argparse
import hashlib
import json
import math
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import numpy as np  # noqa: E402
from scipy import ndimage  # noqa: E402

import ipa_maps  # noqa: E402
import pnm  # noqa: E402

MIN_PIXELS = 100  # "<= 100" removed from both sides
EIGHT = np.ones((3, 3), dtype=bool)


def gt_room_ids(gt_grey: np.ndarray) -> np.ndarray:
    """Per pixel, the index of its ground-truth room (rooms of more than 100 pixels), else -1.

    groundTruthVectorCalculation flood-fills each white (> 250) region with 8-connectivity,
    labels starting at 2 in a CV_32SC1 copy of the 0/255 image; label 255 would collide with
    white, so more than 253 regions are refused rather than emulated.
    """
    white = np.asarray(gt_grey) > ipa_maps.GT_THRESHOLD
    lab, n = ndimage.label(white, structure=EIGHT)
    if n >= 254:
        raise NotImplementedError(f"{n} white regions: ipa's label 255 would collide with white")
    sizes = np.bincount(lab.ravel(), minlength=n + 1)
    keep = np.flatnonzero(sizes > MIN_PIXELS)
    keep = keep[keep > 0]
    ids = np.full(n + 1, -1, dtype=np.int64)
    ids[keep] = np.arange(len(keep))
    return ids[lab]


def label_segments(labels: np.ndarray) -> list[np.ndarray]:
    """Flat pixel indices of each segment: pixels grouped by label != 0 (not by connectivity),
    in ascending label order (std::map), segments of more than 100 pixels."""
    flat = np.asarray(labels).ravel().astype(np.int64)
    nz = np.flatnonzero(flat != 0)
    order = np.argsort(flat[nz], kind="stable")
    nz = nz[order]
    values, starts = np.unique(flat[nz], return_index=True)
    groups = np.split(nz, starts[1:]) if len(values) else []
    return [g for g in groups if len(g) > MIN_PIXELS]


def precision_recall(gt_ids: np.ndarray, segments: list[np.ndarray]) -> dict:
    """computePrecisionRecall over pixel sets (a segment is a flat index array; sets may overlap)."""
    gt_flat = gt_ids.ravel()
    n_gt = int(gt_flat.max(initial=-1)) + 1
    gt_sizes = np.bincount(gt_flat[gt_flat >= 0], minlength=n_gt).astype(float)
    overlap = np.zeros((len(segments), n_gt))
    for v, seg in enumerate(segments):
        g = gt_flat[seg]
        overlap[v] = np.bincount(g[g >= 0], minlength=n_gt)[:n_gt]
    seg_sizes = np.array([len(s) for s in segments], dtype=float)

    def ratio(a, b):
        return float(a / b) if b != 0 else math.nan

    best_p = overlap.max(axis=1) if n_gt else np.zeros(len(segments))
    best_r = overlap.max(axis=0) if len(segments) else np.zeros(n_gt)
    return {
        "precision_micro": ratio(float(np.sum(best_p / seg_sizes)) if len(segments) else 0.0, len(segments)),
        "precision_macro": ratio(float(best_p.sum()), float(seg_sizes.sum())),
        "recall_micro": ratio(float(np.sum(best_r / gt_sizes)) if n_gt else 0.0, n_gt),
        "recall_macro": ratio(float(best_r.sum()), float(gt_sizes.sum())),
        "segments": len(segments),
        "gt_rooms": n_gt,
    }


def polygon_pixels(corners: list[list[float]], shape: tuple[int, int]) -> np.ndarray:
    """Flat indices of the pixels whose centre lies in a convex polygon (image coordinates,
    x right, y down, pixel (u, v) centred at (u + 0.5, v + 0.5)); edges count as inside."""
    h, w = shape
    c = np.asarray(corners, dtype=float)
    lo = np.floor(c.min(axis=0)).astype(int)
    hi = np.ceil(c.max(axis=0)).astype(int)
    u0, v0 = max(lo[0], 0), max(lo[1], 0)
    u1, v1 = min(hi[0], w), min(hi[1], h)
    if u1 <= u0 or v1 <= v0:
        return np.zeros(0, dtype=np.int64)
    uu, vv = np.meshgrid(np.arange(u0, u1) + 0.5, np.arange(v0, v1) + 0.5)
    signs = []
    for i in range(len(c)):
        a, b = c[i], c[(i + 1) % len(c)]
        signs.append((b[0] - a[0]) * (vv - a[1]) - (b[1] - a[1]) * (uu - a[0]))
    s = np.stack(signs)
    inside = np.all(s >= 0, axis=0) | np.all(s <= 0, axis=0)
    vs, us = np.nonzero(inside)
    return ((vs + v0) * w + (us + u0)).astype(np.int64)


def sha256(path: Path) -> str:
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()


FOUR = np.array([[0, 1, 0], [1, 1, 1], [0, 1, 0]], dtype=bool)
UNKNOWN_GREY = 128  # strictly between OCCUPIED_MAX and FREE_MIN: Unknown to the bin (the rasters' own unknown)


def s1_origin(grey: np.ndarray, free: np.ndarray | None = None) -> tuple[int, int] | None:
    """S1's origin, as vigil_recon_rooms picks it: the free pixel (u, v) whose centre is nearest
    the image centre, ties to the first in row order; None without free pixels."""
    free = (np.asarray(grey) >= ipa_maps.FREE_MIN) if free is None else free
    h, w = free.shape
    v, u = np.nonzero(free)
    if len(u) == 0:
        return None
    d = (u + 0.5 - w / 2) ** 2 + (v + 0.5 - h / 2) ** 2
    k = int(np.argmin(d))  # np.nonzero is row order, argmin takes the first minimum
    return int(u[k]), int(v[k])


def largest_region_mask(grey: np.ndarray) -> np.ndarray:
    """The largest 4-connected free region (ties: the one first in row order)."""
    lab, n = ndimage.label(np.asarray(grey) >= ipa_maps.FREE_MIN, structure=FOUR)
    if n == 0:
        return np.zeros(lab.shape, bool)
    sizes = np.bincount(lab.ravel(), minlength=n + 1)
    sizes[0] = 0
    return lab == int(np.argmax(sizes))


def largest_region_input(grey: np.ndarray) -> np.ndarray:
    """A DIAGNOSTIC (--origin-rule largest-region-masked), not Amendment 9's rule: free pixels
    outside the largest 4-connected free region become unknown, so the bin's own "free pixel
    nearest the image centre" lies in that region. Occupied and unknown pixels are unchanged, but
    the map is not: the steps read free floor beyond their reach (it changed 1 of 98 seen plans'
    labels per step), so the amendment's rule passes --origin instead."""
    g = np.array(grey, dtype=np.uint8, copy=True)
    g[(g >= ipa_maps.FREE_MIN) & ~largest_region_mask(g)] = UNKNOWN_GREY
    return g


def reach_shares(grey: np.ndarray) -> dict:
    """Each plan's reachable share of its free floor: the 4-connected free region of S1's origin,
    and the largest region (the amended rule's), over all free pixels."""
    free = np.asarray(grey) >= ipa_maps.FREE_MIN
    total = int(free.sum())
    lab, _ = ndimage.label(free, structure=FOUR)
    o = s1_origin(grey, free)
    big = largest_region_mask(grey)
    s1 = int((lab == lab[o[1], o[0]]).sum()) if o else 0
    return {"free_px": total, "s1_origin": o, "s1_reachable_share": s1 / total if total else None,
            "largest_region_share": int(big.sum()) / total if total else None,
            "s1_origin_in_largest": bool(o is not None and big[o[1], o[0]]), "amended_origin": s1_origin(grey, big)}


def dock_origin(path: Path, grey: np.ndarray) -> dict:
    """The sim apartments' dock (RECON-IMPL's dock.json): `startPixel` [U, V] is the first free cell
    within 3 of the map origin's cell, structure.rs's own search, and is passed as --origin;
    `originPixel` is that origin's cell. With the share of free floor 4-connected to startPixel."""
    d = json.loads(Path(path).read_text())
    u, v = (int(x) for x in d["startPixel"])
    free = np.asarray(grey) >= ipa_maps.FREE_MIN
    if not (0 <= v < free.shape[0] and 0 <= u < free.shape[1]) or not free[v, u]:
        raise SystemExit(f"{path}: startPixel {u},{v} is not a free pixel of the map")
    lab, _ = ndimage.label(free, structure=FOUR)
    return {"start_pixel": (u, v), "origin_pixel": d.get("originPixel"),
            "dock_reachable_share": float((lab == lab[v, u]).sum() / free.sum())}


def bin_command(args, name: str, map_path: Path | None = None, origin: tuple[int, int] | None = None) -> list[str]:
    """The room bin's command line for one map (recorded in runs.json); `origin` (u, v) is passed
    as the bin's --origin U,V (image column and row from the top-left)."""
    decoded, out = Path(args.decoded), Path(args.out)
    cmd = [args.bin, "--map", str(map_path or decoded / f"{name}.pgm"), "--res", str(args.res),
           "--free-min", str(ipa_maps.FREE_MIN), "--occupied-max", str(args.occupied_max),
           "--labels", str(out / "labels" / f"{name}.pgm"), "--json", str(out / "json" / f"{name}.json")]
    if args.max_wall_m:
        cmd += ["--max-wall-m", str(args.max_wall_m)]  # an ungated, tuned diagnostic
    if origin is not None:
        cmd += ["--origin", f"{origin[0]},{origin[1]}"]
    return cmd + [a for pair in args.bin_arg for a in pair]  # e.g. the new step's --room-upper-m2 47 (IPA_DEFAULTS)


def cmd_ours(args) -> int:
    out = Path(args.out)
    (out / "labels").mkdir(parents=True, exist_ok=True)
    (out / "json").mkdir(parents=True, exist_ok=True)
    runs = {}
    if not (args.decoded or args.map_template):
        raise SystemExit("ours needs --decoded DIR or --map-template PATH")
    for name in ipa_maps.names(args.names_file):
        src = Path(args.map_template.format(name=name)) if args.map_template else Path(args.decoded) / f"{name}.pgm"
        grey = pnm.read(src)
        shares = reach_shares(grey)
        map_path, origin = (src if args.map_template else None), None
        if args.origin_rule == "largest-region":
            origin = shares["amended_origin"]  # the bin gets the same map, only the origin moved
        elif args.origin_rule == "dock":
            if not args.dock_template:
                raise SystemExit("--origin-rule dock needs --dock-template (a dock.json path with {name})")
            shares.update(dock_origin(Path(args.dock_template.format(name=name)), grey))
            origin = shares["start_pixel"]
        elif args.origin_rule == "largest-region-masked":
            (out / "inputs").mkdir(exist_ok=True)  # a diagnostic only: the map itself changes
            map_path = out / "inputs" / f"{name}.pgm"
            pnm.write(map_path, largest_region_input(grey))
        cmd = bin_command(args, name, map_path, origin)
        t0 = time.monotonic()
        r = subprocess.run(cmd, capture_output=True, text=True)
        runs[name] = {"cmd": cmd, "status": r.returncode, "wall_s": time.monotonic() - t0, "stdout": r.stdout.strip(), "stderr": r.stderr.strip(),
                      "origin_rule": args.origin_rule, "reach": shares}
        print(r.stdout.strip() or r.stderr.strip(), flush=True)
        if r.returncode != 0:
            raise SystemExit(f"{name}: {r.stderr.strip()}")
    (out / "runs.json").write_text(json.dumps({"bin_sha256": sha256(Path(args.bin)), "runs": runs}, indent=1))
    return 0


def score_map(gt_ids: np.ndarray, labels: np.ndarray) -> dict:
    if labels.shape != gt_ids.shape:
        raise ValueError(f"labels {labels.shape} against ground truth {gt_ids.shape}")
    return precision_recall(gt_ids, label_segments(labels))


def cmd_score(args) -> int:
    decoded = Path(args.decoded)
    sets = dict(s.split("=", 1) for s in args.set)
    names = ipa_maps.names(args.names_file)
    out = {"maps": names, "sets": {k: {} for k in sets}, "inputs": {}}
    if args.ours_json:
        out["sets"]["ours_rectangles"] = {}
    for name in names:
        gt_path = decoded / f"{ipa_maps.plan_of(name)}_gt.pgm"
        gt_ids = gt_room_ids(pnm.read(gt_path))
        out["inputs"][name] = {"gt": str(gt_path), "gt_sha256": sha256(gt_path)}
        for k, d in sets.items():
            p = Path(d) / f"{name}.pgm"
            if not p.exists():
                out["sets"][k][name] = None
                continue
            out["sets"][k][name] = {**score_map(gt_ids, pnm.read(p)), "file": str(p), "sha256": sha256(p)}
        if args.ours_json:
            rep = json.loads((Path(args.ours_json) / f"{name}.json").read_text())
            segs = [polygon_pixels(r["cornersImage"], gt_ids.shape) for r in rep["rooms"]]
            segs = [s for s in segs if len(s) > MIN_PIXELS]
            out["sets"]["ours_rectangles"][name] = precision_recall(gt_ids, segs)
    Path(args.out).write_text(json.dumps(out, indent=1))
    print(f"wrote {args.out}")
    return 0


KEYS = ("precision_macro", "recall_macro", "precision_micro", "recall_micro")


def means(rows: dict, names: list[str]) -> dict:
    """Mean over the maps of each value, NaN (and a missing map) counted as 0; the NaN maps named."""
    out = {}
    for k in KEYS:
        vals = [rows.get(n)[k] if rows.get(n) else math.nan for n in names]
        out[k] = sum(0.0 if math.isnan(v) else v for v in vals) / len(names)
    out["nan_maps"] = [n for n in names if not rows.get(n) or any(math.isnan(rows[n][k]) for k in KEYS)]
    return out


REFERENCE_SETS = ("morphological", "distance", "voronoi")


def gate(scores: dict, ours: str = "ours", ref: str = "morphological") -> dict:
    """S1 rooms (and Amendment 4, set by set): precision and recall each at least ipa
    morphological's minus 0.10, means over the scored set's own maps (scores["maps"])."""
    names = scores.get("maps", ipa_maps.MAPS)
    m_ours, m_ref = means(scores["sets"][ours], names), means(scores["sets"][ref], names)
    out = {"maps": len(names)}
    for reading, (p, r) in {"primary (ipa *_macro)": ("precision_macro", "recall_macro"),
                            "secondary (ipa *_micro)": ("precision_micro", "recall_micro")}.items():
        ok_p = m_ours[p] >= m_ref[p] - 0.10
        ok_r = m_ours[r] >= m_ref[r] - 0.10
        out[reading] = {ours: [m_ours[p], m_ours[r]], "morphological": [m_ref[p], m_ref[r]],
                        "bar": [m_ref[p] - 0.10, m_ref[r] - 0.10],
                        "pass": bool(ok_p and ok_r), "precision_ok": bool(ok_p), "recall_ok": bool(ok_r)}
    return out


def select(scores: dict, sets: list[str], keep: str = "morphological", margin: float = 0.01) -> dict:
    """Amendment 7's method choice on training plans: per method, the mean over the plans of the
    mean of pooled precision and pooled recall (ipa's *_macro); the highest wins; `keep` is kept
    if within `margin` of the best. A plan a method returned nothing for is named, and scores 0
    in that method's means (as `means` counts it)."""
    names = scores["maps"]
    rows = {}
    for s in sets:
        m = means(scores["sets"][s], names)
        rows[s] = {"precision": m["precision_macro"], "recall": m["recall_macro"],
                   "objective": (m["precision_macro"] + m["recall_macro"]) / 2,
                   "failed_plans": [n for n in names if not scores["sets"][s].get(n)], "nan_plans": m["nan_maps"]}
    best = max(sets, key=lambda s: rows[s]["objective"])
    kept = keep in rows and rows[best]["objective"] - rows[keep]["objective"] <= margin
    return {"plans": len(names), "methods": rows, "best": best, "keep": keep, "margin": margin,
            "decision": keep if kept else best,
            "rule": f"highest objective wins; {keep} is kept if within {margin} of the best"}


def official_agreement(scores: dict, set_name: str, jsonl: Path) -> dict:
    """Largest difference between this port and ipa's C++ (pr_check) on one set."""
    worst, n = 0.0, 0
    for line in jsonl.read_text().splitlines():
        row = json.loads(line)
        ours = scores["sets"][set_name].get(row["map"])
        if ours is None:
            continue
        n += 1
        for k in KEYS:
            a, b = ours[k], row["official"][k]
            if math.isnan(a) and math.isnan(b):
                continue
            worst = max(worst, abs(a - b) if not (math.isnan(a) or math.isnan(b)) else math.inf)
    return {"maps": n, "max_abs_diff": worst}


def cmd_table(args) -> int:
    scores = json.loads(Path(args.scores).read_text())
    sets = list(scores["sets"])
    print("| map | " + " | ".join(f"{s} P/R (macro) | {s} P/R (micro)" for s in sets) + " |")
    print("|---|" + "---|---|" * len(sets))
    maps = scores.get("maps", ipa_maps.MAPS)
    for name in maps:
        cells = []
        for s in sets:
            r = scores["sets"][s].get(name)
            cells += ["-", "-"] if not r else [f"{r['precision_macro']:.3f} / {r['recall_macro']:.3f}", f"{r['precision_micro']:.3f} / {r['recall_micro']:.3f}"]
        print(f"| {name} | " + " | ".join(cells) + " |")
    groups = (("mean, 40 maps", ipa_maps.MAPS), ("mean, 20 plans", ipa_maps.PLANS),
              ("mean, 20 furnished", [p + "_furnitures" for p in ipa_maps.PLANS])) if list(maps) == ipa_maps.MAPS else ((f"mean, {len(maps)} maps", maps),)
    for label, names in groups:
        cells = []
        for s in sets:
            m = means(scores["sets"][s], names)
            cells += [f"{m['precision_macro']:.3f} / {m['recall_macro']:.3f}", f"{m['precision_micro']:.3f} / {m['recall_micro']:.3f}"]
        print(f"| **{label}** | " + " | ".join(cells) + " |")
    if "morphological" in scores["sets"]:
        for s in sets:
            if s not in REFERENCE_SETS:
                print(json.dumps({s: gate(scores, s)}, indent=1))
    for spec in args.official:
        name, path = spec.split("=", 1)
        print(f"agreement with ipa's C++ on {name}: {official_agreement(scores, name, Path(path))}")
    return 0


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    o = sub.add_parser("ours")
    o.add_argument("--bin", required=True)
    o.add_argument("--decoded", default="", help="DIR of <name>.pgm maps (or --map-template)")
    o.add_argument("--map-template", default="", help="each map's own path, with {name} (the robot rig's ours_occupancy.pgm), read in place")
    o.add_argument("--out", required=True)
    o.add_argument("--occupied-max", type=int, default=ipa_maps.OCCUPIED_MAX, help="pixels at or below are Occupied (ipa_maps.OCCUPIED_MAX)")
    o.add_argument("--max-wall-m", type=float, default=0.0, help="ungated diagnostic: override StructureConfig.max_wall_m")
    o.add_argument("--names-file", default="", help="another map set's names (one per line); default ipa's 40")
    o.add_argument("--dock-template", default="", help="--origin-rule dock: each map's dock.json, with {name} (its startPixel goes to --origin)")
    o.add_argument("--origin-rule", choices=("s1", "largest-region", "dock", "largest-region-masked"), default="s1",
                   help="s1: the bin's own S1 rule; largest-region: Amendment 9's origin, passed as the bin's --origin U,V "
                        "(the map unchanged); largest-region-masked: a DIAGNOSTIC only, not Amendment 9's rule (free "
                        "pixels outside the region set to unknown, which changes the map)")
    o.add_argument("--bin-arg", nargs=2, action="append", default=[], metavar=("FLAG", "VALUE"),
                   help="a further flag for the bin, given as is (the new step's --room-upper-m2 / --room-lower-m2); "
                        "every map's command line is recorded in runs.json")
    o.add_argument("--res", type=float, default=ipa_maps.MAP_RESOLUTION_M, help="metres per pixel (ipa's maps and Amendment 4's rasters: 0.05)")
    s = sub.add_parser("score")
    s.add_argument("--names-file", default="", help="another map set's names (one per line); default ipa's 40")
    s.add_argument("--decoded", required=True)
    s.add_argument("--set", action="append", required=True, help="NAME=DIR of <map>.pgm label images")
    s.add_argument("--ours-json", default="")
    s.add_argument("--out", required=True)
    t = sub.add_parser("table")
    t.add_argument("--scores", required=True)
    t.add_argument("--official", action="append", default=[], help="NAME=JSONL from run.sh prcheck")
    c = sub.add_parser("select")
    c.add_argument("--scores", required=True)
    c.add_argument("--sets", default="morphological,distance,voronoi")
    c.add_argument("--keep", default="morphological")
    c.add_argument("--margin", type=float, default=0.01)
    c.add_argument("--out", default="")
    gc = sub.add_parser("gt-check")
    gc.add_argument("--decoded", required=True)
    gc.add_argument("--names-file", default="")
    sl = sub.add_parser("same-labels")
    sl.add_argument("--a", required=True)
    sl.add_argument("--b", required=True)
    sl.add_argument("--names-file", default="")
    a = ap.parse_args(argv)
    return {"ours": cmd_ours, "score": cmd_score, "table": cmd_table, "select": cmd_select, "same-labels": cmd_same_labels, "gt-check": cmd_gt_check}[a.cmd](a)


def gt_check(gt: np.ndarray, grey: np.ndarray) -> dict:
    """A ground-truth image against ipa's _gt_segmentation form, as RECON-IMPL draws it (rooms filled
    white and outlined black on a black background, in the map's own pixels): only 0 and 255, the
    map's size, a black border, the rooms as 8-connected white regions; and how much of the white
    is not free floor in the map (rooms drawn at the wall faces cover some unknown or occupied)."""
    gt, grey = np.asarray(gt), np.asarray(grey)
    levels = sorted(int(v) for v in np.unique(gt))
    border = np.concatenate([gt[0], gt[-1], gt[:, 0], gt[:, -1]]) if gt.ndim == 2 else np.zeros(0)
    ok_shape = gt.shape == grey.shape
    ids = gt_room_ids(gt) if gt.size else np.zeros(0)
    rooms = int(ids.max()) + 1 if gt.size else 0
    white = gt > ipa_maps.GT_THRESHOLD
    nw = max(int(white.sum()), 1)
    out = {"levels": levels, "shape": list(gt.shape), "map_shape": list(grey.shape), "same_size": ok_shape,
           "border_black": bool(len(border) and np.all(border == 0)), "rooms_over_100_px": rooms,
           "white_regions": int(ndimage.label(white, structure=EIGHT)[1]), "room_px": [int((ids == i).sum()) for i in range(rooms)],
           "white_not_free_share": None, "white_unknown_share": None, "white_occupied_share": None}
    if ok_shape:
        # ipa labels free pixels only, so the free share of the rooms caps every method's recall.
        out["white_not_free_share"] = float((white & (grey < ipa_maps.FREE_MIN)).sum() / nw)
        out["white_occupied_share"] = float((white & (grey <= ipa_maps.OCCUPIED_MAX)).sum() / nw)
        out["white_unknown_share"] = out["white_not_free_share"] - out["white_occupied_share"]
    out["ok"] = bool(levels in ([0, 255], [0], [255]) and ok_shape and out["border_black"] and rooms > 0)
    return out


def cmd_gt_check(args) -> int:
    names = ipa_maps.names(args.names_file)
    rows = {n: gt_check(pnm.read(Path(args.decoded) / f"{ipa_maps.plan_of(n)}_gt.pgm"), pnm.read(Path(args.decoded) / f"{n}.pgm")) for n in names}
    print(json.dumps({"all_ok": all(r["ok"] for r in rows.values()), "maps": rows}, indent=1))
    return 0 if all(r["ok"] for r in rows.values()) else 1


def same_labels(a: Path, b: Path, names: list[str]) -> dict:
    """Which maps' label images differ byte for byte between two runs, and which are missing."""
    diff, missing = [], []
    for n in names:
        pa, pb = a / f"{n}.pgm", b / f"{n}.pgm"
        if not (pa.exists() and pb.exists()):
            missing.append(n)
        elif pa.read_bytes() != pb.read_bytes():
            diff.append(n)
    return {"maps": len(names), "identical": len(names) - len(diff) - len(missing), "differ": diff, "missing": missing}


def cmd_same_labels(args) -> int:
    names = [s.strip() for s in Path(args.names_file).read_text().split()] if args.names_file else sorted(p.stem for p in Path(args.a).glob("*.pgm"))
    out = same_labels(Path(args.a), Path(args.b), names)
    print(json.dumps(out, indent=1))
    return 0


def cmd_select(args) -> int:
    out = select(json.loads(Path(args.scores).read_text()), args.sets.split(","), args.keep, args.margin)
    if args.out:
        Path(args.out).write_text(json.dumps(out, indent=1))
    print(json.dumps(out, indent=1))
    return 0


if __name__ == "__main__":
    sys.exit(main())
