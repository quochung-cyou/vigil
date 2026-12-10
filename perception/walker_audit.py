"""The walking aid in a labelled dataset: what the render shows of it, what
train.py's segmentation target makes of that and, with --model, what a
network marks. Written for the diagnosis of M1's walker misses (ROBOTSENS-D30,
2026-11-28) and the audit of M2's data.

  walker_audit.py --data D [--split train] [--model M.onnx] [--limit N]
                  [--pose NAME=X,Y ...] [--frames OUT.jsonl] [--out OUT.json]
  walker_audit.py --check      self-test on synthetic frames (no dataset)

Per frame of a split written by vigil_perception_data (vigil-perception-lab):
- the walker's pixels in the render (seg.u8, class "walker"), the stride-4
  cells they fall in (the frame padded as dataset.py pads it), and the cells
  holding at least k of them;
- the cells the training target labels walker (dataset.cell_majority,
  train.py's rule: the most frequent class of the cell's 16 pixels, ties to
  the lower class index);
- whether that target holds a walker the room node's decoder would report:
  a 4-connected region of at least MIN_OBJECT_CELLS cells (vigil-perception
  decode.rs `regions`), and the same for "at least k walker pixels" targets;
- the walker mask's principal axis in the image (degrees mod 180) and how
  elongated it is, a heading proxy for datasets whose meta has no walker yaw;
- with --model: the cells the network marks walker (per-cell argmax of the
  segmentation logits, decode.rs `labels`) and whether it reports a walker
  (the same region rule), against the visible and the labelled cells.

Frames are grouped by where the walker was set (meta.jsonl `walker`): within
--pose-tol of a named place (defaults: the World's bedside and parking
places, vigil-world apartment Places::aid_bedside and walker_start), pushed
(a person in state WalkingWithAid), or anywhere else. A meta row carrying
`walker_pose` (vigil_walker_poses renders) is grouped by that name instead,
and `walker_yaw` is reported when present.
"""

import argparse
import json
import math
import sys
from pathlib import Path

import numpy as np

from dataset import cell_counts, cell_target, dataset_classes, pad
from vigil_net import CAMERA_H, CAMERA_W, GRID_H, GRID_W, STRIDE

# vigil-perception decode.rs: smallest walker / robot region kept, cells.
MIN_OBJECT_CELLS = 4
# Walker pixels per cell for the alternative targets reported beside the majority rule.
KS = (1, 2, 3, 4, 6, 8)
# The World's places (vigil-world apartment.rs: Places::aid_bedside, WALKER_PARKING).
DEFAULT_POSES = {"bedside": (1.85, 1.90), "parked": (2.95, 1.15)}
# Classes the thresholded walker target (prio_*) leaves a cell to when they hold its majority.
KEEP_CLASSES = ("person", "robot")


def regions4(mask: np.ndarray) -> list[int]:
    """Sizes of the 4-connected regions of a boolean grid, largest first."""
    h, w = mask.shape
    seen = np.zeros_like(mask, dtype=bool)
    sizes = []
    for y0, x0 in zip(*np.nonzero(mask)):
        if seen[y0, x0]:
            continue
        seen[y0, x0] = True
        stack, n = [(y0, x0)], 0
        while stack:
            y, x = stack.pop()
            n += 1
            for yy, xx in ((y - 1, x), (y + 1, x), (y, x - 1), (y, x + 1)):
                if 0 <= yy < h and 0 <= xx < w and mask[yy, xx] and not seen[yy, xx]:
                    seen[yy, xx] = True
                    stack.append((yy, xx))
        sizes.append(n)
    return sorted(sizes, reverse=True)


def region_split(mark: np.ndarray, walker_cells: np.ndarray) -> tuple[int, int]:
    """Reportable 4-connected regions of `mark` (>= MIN_OBJECT_CELLS) that hold
    a cell of the true walker, and those that hold none (false walkers)."""
    h, w = mark.shape
    seen = np.zeros_like(mark, dtype=bool)
    on = off = 0
    for y0, x0 in zip(*np.nonzero(mark)):
        if seen[y0, x0]:
            continue
        seen[y0, x0] = True
        stack, n, hit = [(y0, x0)], 0, False
        while stack:
            y, x = stack.pop()
            n += 1
            hit |= bool(walker_cells[y, x])
            for yy, xx in ((y - 1, x), (y + 1, x), (y, x - 1), (y, x + 1)):
                if 0 <= yy < h and 0 <= xx < w and mark[yy, xx] and not seen[yy, xx]:
                    seen[yy, xx] = True
                    stack.append((yy, xx))
        if n >= MIN_OBJECT_CELLS:
            on, off = (on + 1, off) if hit else (on, off + 1)
    return on, off


def mask_axis(mask: np.ndarray) -> tuple[float | None, float | None]:
    """Principal axis of a pixel mask, degrees in [0, 180), and its elongation
    (1 - minor/major eigenvalue ratio; 0 = round). None below 10 pixels."""
    ys, xs = np.nonzero(mask)
    if len(xs) < 10:
        return None, None
    c = np.cov(np.stack([xs, ys]).astype(np.float64))
    ev, evec = np.linalg.eigh(c)
    v = evec[:, 1]
    ang = math.degrees(math.atan2(v[1], v[0])) % 180.0
    return ang, float(1.0 - ev[0] / max(ev[1], 1e-9))


def frame_stats(seg_px: np.ndarray, walker: int, n_seg: int, keep: tuple[int, ...] = ()) -> dict:
    """The walker in one frame's per-pixel labels (CAMERA_H x CAMERA_W).
    `keep`: classes a thresholded walker target never takes a cell from
    (prio_* rows: walker where it holds >= k pixels, unless the cell's
    majority is one of these; else the majority)."""
    m = seg_px == walker
    padded = pad(np.ascontiguousarray(seg_px), 0)
    counts = cell_counts(padded, GRID_H, GRID_W, STRIDE, n_seg)
    wc = counts[..., walker]
    major = counts.argmax(-1)
    label = major == walker
    kept = np.isin(major, keep) if keep else np.zeros_like(label)
    lab_regions = regions4(label)
    ang, elong = mask_axis(m)
    r = {
        "px": int(m.sum()),
        "cells": int((wc > 0).sum()),
        "label_cells": int(label.sum()),
        "label_region": lab_regions[0] if lab_regions else 0,
        # Reportable regions (>= MIN_OBJECT_CELLS): two or more is one walker in pieces.
        "label_nregions": sum(n >= MIN_OBJECT_CELLS for n in lab_regions),
        "axis_deg": ang,
        "elongation": elong,
    }
    for k in KS:
        rk = regions4(wc >= k)
        r[f"cells_ge{k}"] = int((wc >= k).sum())
        r[f"region_ge{k}"] = rk[0] if rk else 0
        r[f"nregions_ge{k}"] = sum(n >= MIN_OBJECT_CELLS for n in rk)
        # M2's target (dataset.cell_target, the training code's own) at k.
        pk = regions4(cell_target(padded, n_seg, walker, k, keep) == walker)
        r[f"prio_region_ge{k}"] = pk[0] if pk else 0
        r[f"prio_nregions_ge{k}"] = sum(n >= MIN_OBJECT_CELLS for n in pk)
        r[f"kept_cells_ge{k}"] = int(((wc >= k) & kept & ~label).sum())
    return r, wc, label


def group_of(meta: dict, poses: dict, tol: float, yaw_bin: float | None = None) -> str:
    """The frame's group. With `yaw_bin` (degrees), a named pose is grouped by
    its place (the name before " @ ") and its heading's bin instead."""
    if "walker_draw" in meta:
        # M2's data (sampler WalkerDraw::V2): its draw, without the resident's habit suffix.
        return meta["walker_draw"].split("; ")[0]
    if "walker_pose" in meta:
        if yaw_bin and "walker_yaw" in meta:
            place = meta["walker_pose"].split(" @ ")[0].split(" / ")[0]
            # Headings wrapped into [-180, 180) first (an f32 -π lands just below -180°).
            deg = (math.degrees(meta["walker_yaw"]) + 180.0 + 1e-3) % 360.0 - 180.0
            lo = math.floor((deg + 180.0) / yaw_bin) * yaw_bin - 180.0
            return f"{place} @ [{lo:+.0f}, {lo + yaw_bin:+.0f})"
        return meta["walker_pose"]
    if any(p.get("state") == "WalkingWithAid" for p in meta.get("people", [])):
        return "pushed"
    w = meta.get("walker", [0.0, 0.0])
    for name, (x, y) in poses.items():
        if math.hypot(w[0] - x, w[1] - y) <= tol:
            return name
    return "free"


class Net:
    """An exported VigilNet (ONNX) on CPU, its walker cells per frame."""

    def __init__(self, path: str, walker: int, threads: int):
        import onnxruntime as ort

        so = ort.SessionOptions()
        so.intra_op_num_threads = threads
        so.inter_op_num_threads = 1
        self.sess = ort.InferenceSession(path, so, providers=["CPUExecutionProvider"])
        self.walker = walker

    def walker_cells(self, img: np.ndarray) -> np.ndarray:
        x = pad(img.astype(np.float32), 0) / 255.0
        seg = self.sess.run(["seg"], {"image": x[None, None]})[0][0]
        return seg.argmax(0) == self.walker


def pct(v: list, q: float):
    return float(np.percentile(v, q)) if v else None


def summarise(rows: list[dict], with_model: bool) -> dict:
    vis = [r for r in rows if r["px"] > 0]
    s = {
        "frames": len(rows),
        "walker_visible": len(vis),
        "px_p50": pct([r["px"] for r in vis], 50),
        "cells_p50": pct([r["cells"] for r in vis], 50),
        "label_cells_p50": pct([r["label_cells"] for r in vis], 50),
        "label_cells_over_cells": (sum(r["label_cells"] for r in vis) / max(1, sum(r["cells"] for r in vis))),
        "visible_with_no_label_cell": sum(r["label_cells"] == 0 for r in vis),
        "target_reports_walker": sum(r["label_region"] >= MIN_OBJECT_CELLS for r in vis),
        "target_in_pieces": sum(r.get("label_nregions", 0) >= 2 for r in vis),
    }
    for k in KS:
        s[f"target_ge{k}_reports_walker"] = sum(r[f"region_ge{k}"] >= MIN_OBJECT_CELLS for r in vis)
        if f"prio_region_ge{k}" in (vis[0] if vis else {}):
            s[f"prio_ge{k}_reports_walker"] = sum(r[f"prio_region_ge{k}"] >= MIN_OBJECT_CELLS for r in vis)
            s[f"prio_ge{k}_in_pieces"] = sum(r[f"prio_nregions_ge{k}"] >= 2 for r in vis)
            s[f"prio_ge{k}_cells_left_to_kept_classes"] = sum(r[f"kept_cells_ge{k}"] for r in vis)
    if with_model:
        s["net_reports_walker"] = sum(r["net_region"] >= MIN_OBJECT_CELLS for r in vis)
        s["net_in_pieces"] = sum(r["net_nregions_on_walker"] >= 2 for r in vis)
        s["net_cells_over_cells"] = sum(r["net_on_walker"] for r in vis) / max(1, sum(r["cells"] for r in vis))
        s["net_cells_over_label_cells"] = sum(r["net_on_label"] for r in vis) / max(1, sum(r["label_cells"] for r in vis))
        lab = [r for r in vis if r["label_region"] >= MIN_OBJECT_CELLS]
        nolab = [r for r in vis if r["label_region"] < MIN_OBJECT_CELLS]
        s["net_reports_walker_where_target_does"] = [sum(r["net_region"] >= MIN_OBJECT_CELLS for r in lab), len(lab)]
        s["net_reports_walker_where_target_does_not"] = [sum(r["net_region"] >= MIN_OBJECT_CELLS for r in nolab), len(nolab)]
        s["false_walker_frames_no_walker_visible"] = sum(r["net_region"] >= MIN_OBJECT_CELLS for r in rows if r["px"] == 0)
        s["net_false_regions"] = sum(r["net_nregions_off_walker"] for r in rows)
    axes = [r["axis_deg"] for r in vis if r["axis_deg"] is not None and (r["elongation"] or 0) >= 0.3]
    s["axis_hist_10deg"] = np.histogram(axes, bins=18, range=(0, 180))[0].tolist() if axes else []
    yaws = [r["walker_yaw"] for r in rows if r.get("walker_yaw") is not None]
    if yaws:
        s["yaw_hist_20deg"] = np.histogram(np.degrees(yaws), bins=18, range=(-180, 180))[0].tolist()
    return s


def audit(data: str, split: str, model: str | None, limit: int | None, poses: dict, tol: float, threads: int, frames_out: str | None, yaw_bin: float | None = None) -> dict:
    classes = dataset_classes(data)
    walker = classes.index("walker")
    n_seg = len(classes)
    keep = tuple(classes.index(c) for c in KEEP_CLASSES if c in classes)
    d = Path(data) / split
    meta = [json.loads(l) for l in (d / "meta.jsonl").read_text().splitlines()]
    n = len(meta) if limit is None else min(limit, len(meta))
    seg = np.memmap(d / "seg.u8", np.uint8, "r", shape=(len(meta), CAMERA_H, CAMERA_W))
    images = np.memmap(d / "images.u8", np.uint8, "r", shape=(len(meta), CAMERA_H, CAMERA_W)) if model else None
    net = Net(model, walker, threads) if model else None
    rows = []
    fo = open(frames_out, "w") if frames_out else None
    for i in range(n):
        r, wc, label = frame_stats(np.asarray(seg[i]), walker, n_seg, keep)
        r["i"] = i
        r["group"] = group_of(meta[i], poses, tol, yaw_bin)
        r["walker_xy"] = meta[i].get("walker")
        if "walker_yaw" in meta[i]:
            r["walker_yaw"] = meta[i]["walker_yaw"]
        if net is not None:
            mark = net.walker_cells(np.asarray(images[i]))
            nr = regions4(mark)
            r["net_cells"] = int(mark.sum())
            r["net_region"] = nr[0] if nr else 0
            r["net_on_walker"] = int((mark & (wc > 0)).sum())
            r["net_on_label"] = int((mark & label).sum())
            on, off = region_split(mark, wc > 0)
            r["net_nregions_on_walker"], r["net_nregions_off_walker"] = on, off
        rows.append(r)
        if fo:
            fo.write(json.dumps(r) + "\n")
        if (i + 1) % 2000 == 0:
            print(f"{split}: {i + 1}/{n}", file=sys.stderr)
    if fo:
        fo.close()
    groups = sorted({r["group"] for r in rows})
    return {
        "data": str(data),
        "split": split,
        "model": model,
        "frames": n,
        "rule": "train.py target: per-cell majority (dataset.cell_majority); reported walker: 4-connected region >= 4 cells (decode.rs)",
        "all": summarise(rows, net is not None),
        "groups": {g: summarise([r for r in rows if r["group"] == g], net is not None) for g in groups},
    }


def check() -> None:
    """Synthetic frames with known answers."""
    walker, n_seg = 4, 8
    # 1. Regions: two 4-connected blobs and a diagonal pair (not 4-connected).
    m = np.zeros((6, 8), bool)
    m[0, 0:3] = True
    m[1, 0] = True
    m[4, 4] = m[5, 5] = True
    assert regions4(m) == [4, 1, 1], regions4(m)
    # 1b. Region split: the 4-cell blob holds a walker cell, a second 4-cell
    # blob holds none (a false walker); the single cells are below the size.
    m[3, 4:8] = True
    truth = np.zeros_like(m)
    truth[0, 1] = True
    assert region_split(m, truth) == (1, 1), region_split(m, truth)
    # 2. A walker filling one camera cell exactly is one labelled cell; the
    # camera row 2 cell (rows 2..5 of the image) sits in padded rows 8..11, grid row 2.
    seg = np.zeros((CAMERA_H, CAMERA_W), np.uint8)
    seg[2:6, 8:12] = walker
    r, wc, label = frame_stats(seg, walker, n_seg)
    assert r["px"] == 16 and r["cells"] == 1 and r["label_cells"] == 1 and label[2, 2], r
    # 3. A one-pixel-wide horizontal tube, 40 px long, along a cell row: it
    # touches 10 cells, 4 px each, and the majority rule labels none (floor
    # holds 12 of 16); the >= 4 target is one 10-cell region.
    seg = np.zeros((CAMERA_H, CAMERA_W), np.uint8)
    seg[2:6, 40] = walker  # a vertical 4-px stub: one cell, 4 px
    seg[2, 80:120] = walker
    r, _, _ = frame_stats(seg, walker, n_seg)
    assert r["cells"] == 11 and r["label_cells"] == 0, r
    assert r["region_ge4"] == 10 and r["cells_ge4"] == 11 and r["region_ge1"] == 10, r
    assert r["label_nregions"] == 0 and r["nregions_ge4"] == 1, r
    # 3b. Two 4-cell walker blocks apart: one walker in two pieces.
    seg = np.zeros((CAMERA_H, CAMERA_W), np.uint8)
    seg[2:6, 40:56] = walker
    seg[2:6, 80:96] = walker
    r, _, _ = frame_stats(seg, walker, n_seg)
    assert r["label_nregions"] == 2 and r["label_region"] == 4, r
    # 4. Ties go to the lower class: 8 walker and 8 bed pixels label bed.
    seg = np.zeros((CAMERA_H, CAMERA_W), np.uint8)
    seg[2:6, 8:10] = walker
    seg[2:6, 10:12] = 1
    r, _, _ = frame_stats(seg, walker, n_seg)
    assert r["label_cells"] == 0 and r["cells_ge8"] == 1, r
    # 4b. The thresholded target: the 40-px tube of case 3 over floor is one
    # 10-cell walker region at k = 4; over a person (class 3, kept) it is left
    # to the person, and those 10 cells are counted as left.
    seg = np.zeros((CAMERA_H, CAMERA_W), np.uint8)
    seg[2, 80:120] = walker
    r, _, _ = frame_stats(seg, walker, n_seg, keep=(3, 5))
    assert r["prio_region_ge4"] == 10 and r["kept_cells_ge4"] == 0, r
    seg[3:6, 80:120] = 3
    r, _, _ = frame_stats(seg, walker, n_seg, keep=(3, 5))
    assert r["prio_region_ge4"] == 0 and r["kept_cells_ge4"] == 10 and r["region_ge4"] == 10, r
    # 5. The mask axis of a horizontal bar is 0 deg, of a vertical one 90 deg.
    a, e = mask_axis(np.pad(np.ones((2, 30), bool), 5))
    assert abs(a % 180) < 1e-6 or abs(a - 180) < 1e-6, a
    assert e > 0.9, e
    a, _ = mask_axis(np.pad(np.ones((30, 2), bool), 5))
    assert abs(a - 90) < 1e-6, a
    # 6. Groups: by pose name, pushed, named place within tolerance, free.
    poses = dict(DEFAULT_POSES)
    assert group_of({"walker_pose": "x", "walker": [0, 0]}, poses, 0.05) == "x"
    assert group_of({"people": [{"state": "WalkingWithAid"}], "walker": [1.85, 1.9]}, poses, 0.05) == "pushed"
    assert group_of({"people": [], "walker": [1.86, 1.9]}, poses, 0.05) == "bedside"
    assert group_of({"people": [], "walker": [1.0, 1.0]}, poses, 0.05) == "free"
    assert group_of({"walker_draw": "rest: at the bedside; resident holding it", "walker": [1.85, 1.9]}, poses, 0.05) == "rest: at the bedside"
    assert group_of({"walker_draw": "slide", "walker": [1.5, 1.7]}, poses, 0.05) == "slide"
    named = {"walker_pose": "at the bedside @ -5°", "walker_yaw": math.radians(-5.0)}
    assert group_of(named, poses, 0.05) == "at the bedside @ -5°"
    assert group_of(named, poses, 0.05, 30.0) == "at the bedside @ [-30, +0)", group_of(named, poses, 0.05, 30.0)
    assert group_of({"walker_pose": "parked / nobody", "walker_yaw": 0.0}, poses, 0.05, 30.0) == "parked @ [+0, +30)"
    below = {"walker_pose": "parked", "walker_yaw": -math.pi - 1e-7}
    assert group_of(below, poses, 0.05, 30.0) == "parked @ [-180, -150)", group_of(below, poses, 0.05, 30.0)
    # 7. The summary counts frames whose walker shows but whose target has no walker.
    rows = [dict(px=40, cells=11, label_cells=0, label_region=0, axis_deg=0.0, elongation=0.99, **{f"cells_ge{k}": 0 for k in KS}, **{f"region_ge{k}": (10 if k <= 4 else 0) for k in KS})]
    s = summarise(rows, False)
    assert s["visible_with_no_label_cell"] == 1 and s["target_reports_walker"] == 0 and s["target_ge4_reports_walker"] == 1, s
    # 8. The table has a row per group, the summary's own numbers in it.
    t = table({"all": s, "groups": {"bedside": s}}).splitlines()
    assert len(t) == 4 and t[2].startswith("| all | 1 | 1 |") and t[3].startswith("| bedside |"), t
    print("walker_audit check: OK (regions, cell counts, the majority and thresholded targets, ties, mask axis, groups, summary, table)")


TABLE_COLS = [
    ("frames", "frames"),
    ("walker_visible", "visible"),
    ("px_p50", "px p50"),
    ("cells_p50", "cells p50"),
    ("label_cells_p50", "target cells p50"),
    ("label_cells_over_cells", "target/cells"),
    ("target_reports_walker", "target reportable"),
    ("target_in_pieces", "target in pieces"),
    ("target_ge4_reports_walker", ">=4px reportable"),
    ("prio_ge4_reports_walker", ">=4px kept-rule reportable"),
    ("prio_ge4_in_pieces", ">=4px kept-rule in pieces"),
    ("prio_ge4_cells_left_to_kept_classes", "cells left to person/robot"),
    ("net_reports_walker", "net reports"),
    ("net_in_pieces", "net in pieces"),
    ("net_false_regions", "net false regions"),
    ("net_cells_over_cells", "net cells/cells"),
]


def table(summary: dict) -> str:
    """A summary (--out JSON) as one Markdown table, a row per group."""
    rows = [("all", summary["all"])] + sorted(summary["groups"].items())
    cols = [(k, h) for k, h in TABLE_COLS if any(k in v for _, v in rows)]
    out = ["| group | " + " | ".join(h for _, h in cols) + " |", "|---" * (len(cols) + 1) + "|"]
    for g, v in rows:
        cell = lambda x: "-" if x is None else (f"{x:.3f}" if isinstance(x, float) and not float(x).is_integer() else f"{x:g}" if isinstance(x, float) else str(x))
        out.append(f"| {g} | " + " | ".join(cell(v.get(k)) for k, _ in cols) + " |")
    return "\n".join(out)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--check", action="store_true")
    ap.add_argument("--table", help="print a saved summary (--out JSON) as a table and exit")
    ap.add_argument("--data")
    ap.add_argument("--split", default="train")
    ap.add_argument("--model")
    ap.add_argument("--limit", type=int)
    ap.add_argument("--threads", type=int, default=4)
    ap.add_argument("--pose", action="append", default=[], help="NAME=X,Y: another named place")
    ap.add_argument("--pose-tol", type=float, default=0.05)
    ap.add_argument("--yaw-bin", type=float, help="group named poses by place and heading bins of this many degrees")
    ap.add_argument("--frames", help="per-frame rows (JSON lines)")
    ap.add_argument("--out", help="summary JSON (else stdout)")
    a = ap.parse_args()
    if a.check:
        check()
        return
    if a.table:
        print(table(json.loads(Path(a.table).read_text())))
        return
    if not a.data:
        ap.error("--data is required")
    poses = dict(DEFAULT_POSES)
    for p in a.pose:
        name, xy = p.split("=")
        x, y = (float(v) for v in xy.split(","))
        poses[name] = (x, y)
    res = audit(a.data, a.split, a.model, a.limit, poses, a.pose_tol, a.threads, a.frames, a.yaw_bin)
    text = json.dumps(res, indent=1)
    if a.out:
        Path(a.out).write_text(text + "\n")
    print(text)


if __name__ == "__main__":
    main()
