"""Train VigilNet on the rendered IR dataset.

    ~/tools/venvs/vigil-perception/bin/python perception/train.py \
        --data perception/data --out perception/runs/vigilnet [--epochs 40]

Losses: class-weighted cross-entropy for segmentation, cross-entropy for
posture on person cells only, penalty-reduced focal loss (CenterNet) for the
keypoint heatmaps. Validation every epoch on the val split: cell mIoU,
person-cell posture accuracy and PCK@0.1 from the heatmap peak inside each
labelled person's box. Learning curves -> <out>/curves.json; best epoch (by
val mIoU + posture accuracy + PCK) -> <out>/best.pt; resumes from
<out>/last.pt if present.

`--arch v2` trains VigilNet2: the depth head adds an L1 loss on log range
over the stride-2 cells that see a surface, and validation adds the
standard monocular-depth metrics (Eigen et al., NeurIPS 2014): AbsRel,
RMSE and the share of cells within a factor 1.25 (delta1), over all valid
cells and over person cells; delta1 (all) joins the best-epoch score. The
training split gets the domain randomisation of dataset.randomise.

M3's flags (docs/results/perception_realvideo_preregistration.md RV-B to RV-D,
RV.1.4 and RV.1.5), each off by default, and without them train.py is today's:
- `--people`, `--tone`, `--soft` rv1: dataset.randomise's people, grey-level
  curve and softness steps on the training split (v2 and f only; val is never
  augmented). They go with the checkpoints, and a resume under others is refused.
- `--init BASE`: a fine-tune's start, BASE's best.pt weights only, with a
  fresh optimiser and schedule. It applies only when --out holds no last.pt: a
  resume loads last.pt and ignores --init. BASE's path and sha256 go with the
  checkpoints (init, init_sha256) and into the log.
"""

import argparse
import hashlib
import io
import json
import math
import time
from pathlib import Path

import numpy as np
import torch
import torch.nn.functional as F
from torch.utils.data import DataLoader

from dataset import NO_POSTURE, Split, dataset_classes
from vigil_net import DEPTH_MAX_M, DEPTH_MIN_M, GRID_H, GRID_W, KEYPOINTS, PAD_TOP, POSTURES, SEG_CLASSES, SEG_CLASSES_V2, STRIDE, build, count_macs, count_params

SEG_PERSON = SEG_CLASSES.index("person")

# Rare classes count more [D]: people, walker and robot cover few cells;
# v2's wall and floor are as common as v1's background, chairs rarer than furniture.
SEG_WEIGHT_BY_NAME = {"background": 0.4, "floor": 0.4, "wall": 0.4, "bed": 1.0, "furniture": 1.0, "chair": 1.5, "person": 3.0, "walker": 3.0, "robot": 2.0}
SEG_WEIGHTS = torch.tensor([SEG_WEIGHT_BY_NAME[c] for c in SEG_CLASSES])


def focal_heat_loss(logits: torch.Tensor, target: torch.Tensor, alpha: float = 2.0, beta: float = 4.0) -> torch.Tensor:
    p = torch.sigmoid(logits).clamp(1e-4, 1 - 1e-4)
    pos = target.ge(0.99).float()
    neg = 1 - pos
    pos_loss = -torch.log(p) * (1 - p) ** alpha * pos
    neg_loss = -torch.log(1 - p) * p**alpha * (1 - target) ** beta * neg
    n = pos.sum().clamp(min=1.0)
    return (pos_loss.sum() + neg_loss.sum()) / n


def losses(out, seg, post, heat, depth=None, weights=None):
    s_logits, p_logits, h_logits = out[:3]
    w = SEG_WEIGHTS if weights is None else weights
    l_seg = F.cross_entropy(s_logits, seg, weight=w.to(seg.device))
    l_post = F.cross_entropy(p_logits, post, ignore_index=NO_POSTURE) if (post != NO_POSTURE).any() else s_logits.sum() * 0
    l_heat = focal_heat_loss(h_logits, heat)
    if depth is None:
        return l_seg, l_post, l_heat
    return l_seg, l_post, l_heat, depth_loss(out[3], depth)


def seed_worker(_w):
    """Each loader worker draws its own augmentation stream (torch seeds workers distinctly)."""
    info = torch.utils.data.get_worker_info()
    info.dataset.rng = np.random.default_rng(torch.initial_seed() % 2**32)


def depth_loss(pred: torch.Tensor, target_m: torch.Tensor) -> torch.Tensor:
    """L1 on log range over cells that see a surface (target > 0)."""
    valid = target_m > 0
    if not valid.any():
        return pred.sum() * 0
    t = torch.log(target_m.clamp(DEPTH_MIN_M, DEPTH_MAX_M))
    return (pred[:, 0][valid] - t[valid]).abs().mean()


class DepthTally:
    """Sums for AbsRel, RMSE and delta1 over valid cells: all, person cells, and per true class."""

    def __init__(self, classes=None):
        self.classes = list(classes or [])
        self.s = {k: np.zeros(4) for k in ["all", "person"] + [f"class:{c}" for c in self.classes]}  # n, sum |e|/d, sum e^2, n within 1.25

    def add(self, pred: torch.Tensor, target_m: torch.Tensor, seg2: torch.Tensor):
        d = torch.exp(pred[:, 0].float()).clamp(DEPTH_MIN_M, DEPTH_MAX_M)
        valid = target_m > 0
        groups = [("all", valid), ("person", valid & (seg2 == SEG_PERSON))]
        groups += [(f"class:{c}", valid & (seg2 == i)) for i, c in enumerate(self.classes)]
        for k, m in groups:
            if not m.any():
                continue
            p, t = d[m], target_m[m]
            ratio = torch.maximum(p / t, t / p)
            self.s[k] += np.array([m.sum().item(), ((p - t).abs() / t).sum().item(), ((p - t) ** 2).sum().item(), (ratio < 1.25).sum().item()])

    def result(self) -> dict:
        out = {}
        for k, (n, rel, sq, d1) in self.s.items():
            cells = int(n)
            n = max(float(n), 1.0)
            # Plain floats: checkpoints must load with torch.load(weights_only=True).
            out[k] = {"abs_rel": float(rel) / n, "rmse_m": math.sqrt(float(sq) / n), "delta1": float(d1) / n, "cells": cells}
        return out


@torch.no_grad()
def evaluate(model, loader, device, v2: bool = False, classes=None):
    model.eval()
    classes = list(SEG_CLASSES) if classes is None else classes
    weights = torch.tensor([SEG_WEIGHT_BY_NAME[c] for c in classes])
    n_seg = len(classes)
    inter = torch.zeros(n_seg)
    union = torch.zeros(n_seg)
    post_ok = post_n = 0
    pck_ok = pck_n = 0
    totals = np.zeros(4 if v2 else 3)
    batches = 0
    tally = DepthTally(classes)
    for batch in loader:
        x, seg, post, heat, kps = batch[:5]
        x, seg, post, heat = x.to(device), seg.to(device), post.to(device), heat.to(device)
        out = model(x)
        if v2:
            depth, seg2 = batch[5].to(device), batch[6].to(device)
            totals += np.array([l.item() for l in losses(out, seg, post, heat, depth, weights)])
            tally.add(out[3], depth, seg2)
        else:
            totals += np.array([l.item() for l in losses(out, seg, post, heat, weights=weights)])
        batches += 1
        pred = out[0].argmax(1)
        for c in range(n_seg):
            inter[c] += ((pred == c) & (seg == c)).sum().item()
            union[c] += ((pred == c) | (seg == c)).sum().item()
        m = post != NO_POSTURE
        post_ok += (out[1].argmax(1)[m] == post[m]).sum().item()
        post_n += m.sum().item()
        # PCK@0.1 of the person's box diagonal: peak of each heatmap inside the box (+2 cells).
        h = out[2].cpu()
        for b in range(kps.shape[0]):
            for person in kps[b]:
                vis = person[:, 2] >= 1
                if vis.sum() < 4:
                    continue
                u, v = person[vis, 0], person[vis, 1] + PAD_TOP
                x0, x1, y0, y1 = u.min(), u.max(), v.min(), v.max()
                diag = math.hypot(float(x1 - x0), float(y1 - y0))
                gx0, gx1 = max(int(x0 / STRIDE) - 2, 0), min(int(x1 / STRIDE) + 3, GRID_W)
                gy0, gy1 = max(int(y0 / STRIDE) - 2, 0), min(int(y1 / STRIDE) + 3, GRID_H)
                for j in range(len(KEYPOINTS)):
                    if person[j, 2] < 1:
                        continue
                    win = h[b, j, gy0:gy1, gx0:gx1]
                    k = int(win.argmax())
                    py, px = divmod(k, win.shape[1])
                    pu, pv = (gx0 + px + 0.5) * STRIDE, (gy0 + py + 0.5) * STRIDE
                    d = math.hypot(pu - float(person[j, 0]), pv - float(person[j, 1] + PAD_TOP))
                    pck_ok += d <= 0.1 * max(diag, 16.0)
                    pck_n += 1
    iou = (inter / union.clamp(min=1)).tolist()
    res = {
        "loss_seg": float(totals[0] / batches),
        "loss_posture": float(totals[1] / batches),
        "loss_heat": float(totals[2] / batches),
        "iou": dict(zip(classes, iou)),
        "miou": float(np.mean(iou)),
        "posture_acc": post_ok / max(post_n, 1),
        "pck_010": pck_ok / max(pck_n, 1),
    }
    if v2:
        res["loss_depth"] = float(totals[3] / batches)
        res["depth"] = tally.result()
    return res


RV_FLAGS = ("people", "tone", "soft")


def start_from(out: Path, init: Path | None) -> str:
    """How a run starts (RV.1.5): "resume" when out holds a last.pt, which wins
    over --init; "init" when --init names a base and out holds no last.pt; else
    "scratch"."""
    if (out / "last.pt").exists():
        return "resume"
    return "init" if init is not None else "scratch"


def load_init(model, path: Path, device) -> dict:
    """--init: the base's best.pt weights only, read once, so the weights loaded
    are the bytes hashed. Returns the run's record of the base."""
    blob = Path(path).read_bytes()
    model.load_state_dict(torch.load(io.BytesIO(blob), map_location=device)["model"])
    return {"init": str(path), "init_sha256": hashlib.sha256(blob).hexdigest()}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--data", default="perception/data")
    ap.add_argument("--out", default="perception/runs/vigilnet")
    ap.add_argument("--epochs", type=int, default=40)
    ap.add_argument("--batch", type=int, default=64)
    ap.add_argument("--lr", type=float, default=2e-3)
    ap.add_argument("--workers", type=int, default=8)
    ap.add_argument("--arch", choices=["v1", "v2", "f"], default="v1")
    ap.add_argument("--backbone", type=Path, default=None, help="--arch f: the OpenMMLab checkpoint its backbone starts from")
    ap.add_argument("--limit", type=int, default=None, help="frames per split (smoke runs)")
    ap.add_argument("--time-steps", type=int, default=None, help="time this many training steps, print the cost, and stop (no checkpoint)")
    ap.add_argument("--cpu", action="store_true", help="train on the CPU even if a GPU is visible")
    ap.add_argument("--walker-cell-px", type=int, default=0,
                    help="the walker's cell target (dataset.cell_target): a cell is walker where it holds at least this many "
                         "walker pixels and its majority is not person or robot; 0 (the default) is the majority rule (M1)")
    ap.add_argument("--people", choices=["off", "rv1"], default="off",
                    help="RV-B (dataset.people_rv1): each person's reflectance and texture, per person from instance.u8; off is today's")
    ap.add_argument("--tone", choices=["off", "rv1"], default="off",
                    help="RV-C (dataset.tone_rv1): a random monotone grey-level curve, exposure gain and clipping; off is today's")
    ap.add_argument("--soft", choices=["off", "rv1"], default="off",
                    help="RV-D (dataset.soft_rv1): the wider blur in place of today's, then a down-and-up resample; off is today's")
    ap.add_argument("--init", type=Path, default=None,
                    help="a base's best.pt: its weights only start the run (fresh optimiser and schedule); "
                         "only when --out holds no last.pt, a resume ignores it")
    a = ap.parse_args()
    # Arm F (VigilNetF) trains on v2's labels with v2's losses, depth included.
    v2 = a.arch in ("v2", "f")
    if (a.arch == "f") != (a.backbone is not None):
        raise SystemExit("--backbone goes with --arch f, and --arch f needs it")
    # M3's flags, recorded with the checkpoints when on (as the walker rule).
    recipe = {k: getattr(a, k) for k in RV_FLAGS if getattr(a, k) != "off"}
    if recipe and not v2:
        raise SystemExit("--people, --tone and --soft act on v2's augmentation: --arch v2 or f")
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    classes = dataset_classes(a.data)
    want = SEG_CLASSES_V2 if v2 else SEG_CLASSES
    if list(classes) != list(want):
        raise SystemExit(f"--arch {a.arch} needs a dataset labelled with {want}; {a.data} has {classes}")
    weights = torch.tensor([SEG_WEIGHT_BY_NAME[c] for c in classes])
    torch.manual_seed(0)
    device = "cuda" if torch.cuda.is_available() and not a.cpu else "cpu"
    train = Split(a.data, "train", augment=True, v2=v2, limit=a.limit, walker_cell_px=a.walker_cell_px, people=a.people, tone=a.tone, soft=a.soft)
    val = Split(a.data, "val", v2=v2, limit=a.limit, walker_cell_px=a.walker_cell_px)
    # --workers 0 loads in the main process (the cost measurement: one process holds all the CPU time).
    keep = a.workers > 0
    tl = DataLoader(train, a.batch, shuffle=True, num_workers=a.workers, drop_last=True, persistent_workers=keep, worker_init_fn=seed_worker if v2 else None)
    vl = DataLoader(val, a.batch, num_workers=a.workers, persistent_workers=keep)
    model = build(a.arch)
    if a.backbone:
        model.load_backbone(a.backbone)
    model = model.to(device)
    if a.time_steps:
        return time_steps(a, model, tl, device, v2, weights)
    opt = torch.optim.AdamW(model.parameters(), lr=a.lr, weight_decay=1e-4)
    steps = a.epochs * len(tl)
    sched = torch.optim.lr_scheduler.OneCycleLR(opt, max_lr=a.lr, total_steps=steps, pct_start=0.1)
    curves, start, best = [], 0, -1.0
    last = out / "last.pt"
    # The walker target rule goes with the checkpoints when it is not M1's (0),
    # and a resume under another rule is refused.
    target = {"walker_cell_px": a.walker_cell_px} if a.walker_cell_px else {}
    target.update(recipe)
    how = start_from(out, a.init)
    if how == "resume":
        ck = torch.load(last, map_location=device)
        if ck.get("walker_cell_px", 0) != a.walker_cell_px:
            raise SystemExit(f"{last} was trained with --walker-cell-px {ck.get('walker_cell_px', 0)}, not {a.walker_cell_px}")
        for k in RV_FLAGS:
            if ck.get(k, "off") != getattr(a, k):
                raise SystemExit(f"{last} was trained with --{k} {ck.get(k, 'off')}, not {getattr(a, k)}")
        model.load_state_dict(ck["model"])
        opt.load_state_dict(ck["opt"])
        sched.load_state_dict(ck["sched"])
        curves, start, best = ck["curves"], ck["epoch"] + 1, ck["best"]
        # The run's base, if it had one, stays its first start's.
        target.update({k: ck[k] for k in ("init", "init_sha256") if k in ck})
        print(f"resumed at epoch {start}")
        if a.init is not None:
            print(f"--init {a.init} ignored: {last} wins")
    elif how == "init":
        target.update(load_init(model, a.init, device))
        print(f"init: weights of {target['init']} (sha256 {target['init_sha256']}); fresh optimiser and schedule")
    if recipe:
        print("augmentation flags: " + "  ".join(f"--{k} {getattr(a, k)}" for k in RV_FLAGS))
    print(f"arch {a.arch}  train {len(train)}  val {len(val)}  params {count_params(model):,}  MACs {count_macs(build(a.arch)):,}  device {device}  walker target {a.walker_cell_px or 'majority'}")
    for epoch in range(start, a.epochs):
        model.train()
        t0, run = time.time(), np.zeros(4 if v2 else 3)
        for i, batch in enumerate(tl):
            x, seg, post, heat = (t.to(device) for t in batch[:4])
            depth = batch[5].to(device) if v2 else None
            with torch.autocast(device, dtype=torch.bfloat16, enabled=device == "cuda"):
                out_ = model(x)
            ls = losses([o.float() for o in out_], seg, post, heat, depth, weights)
            loss = sum(ls)
            opt.zero_grad(set_to_none=True)
            loss.backward()
            torch.nn.utils.clip_grad_norm_(model.parameters(), 5.0)
            opt.step()
            sched.step()
            run += np.array([l.item() for l in ls])
        train_l = run / len(tl)
        v = evaluate(model, vl, device, v2, classes)
        score = v["miou"] + v["posture_acc"] + v["pck_010"] + (v["depth"]["all"]["delta1"] if v2 else 0.0)
        row = {
            "epoch": epoch,
            "train_loss_seg": float(train_l[0]),
            "train_loss_posture": float(train_l[1]),
            "train_loss_heat": float(train_l[2]),
            **({"train_loss_depth": float(train_l[3])} if v2 else {}),
            **{f"val_{k}": val for k, val in v.items()},
            "lr": sched.get_last_lr()[0],
            "seconds": time.time() - t0,
        }
        curves.append(row)
        if score > best:
            best = score
            torch.save({"model": model.state_dict(), "epoch": epoch, "val": v, "arch": a.arch, **target}, out / "best.pt")
        torch.save({"model": model.state_dict(), "opt": opt.state_dict(), "sched": sched.state_dict(), "curves": curves, "epoch": epoch, "best": best, "arch": a.arch, **target}, last)
        (out / "curves.json").write_text(json.dumps(curves, indent=1))
        dtxt = ""
        if v2:
            da, dp = v["depth"]["all"], v["depth"]["person"]
            dtxt = f"  depth AbsRel {da['abs_rel']:.3f} RMSE {da['rmse_m']:.3f} d1 {da['delta1']:.3f} (person {dp['abs_rel']:.3f}/{dp['delta1']:.3f})"
        print(
            f"epoch {epoch:2d}  train {train_l.sum():.3f}  val seg {v['loss_seg']:.3f} post {v['loss_posture']:.3f} heat {v['loss_heat']:.3f}"
            f"  mIoU {v['miou']:.3f} person {v['iou']['person']:.3f}  posture {v['posture_acc']:.3f}  PCK {v['pck_010']:.3f}{dtxt}  {row['seconds']:.0f}s",
            flush=True,
        )
        # A supervisor (tools/perception/gpu_run.py) asks for a clean stop by creating
        # <out>/STOP: the epoch's checkpoints are saved, so the run resumes from last.pt.
        if (out / "STOP").exists():
            print(f"stopped after epoch {epoch} on {out / 'STOP'}: resume from last.pt", flush=True)
            return


def time_steps(a, model, tl, device, v2: bool, weights) -> None:
    """The cost of training: --time-steps optimiser steps of the real loop (data loading,
    forward, losses, backward, step), after 2 untimed warm-up steps; prints one JSON line
    with the projected cost of --epochs. Nothing is saved. CPU time is the process's
    (all its threads); with --workers 0 that is the whole step, loading included, the
    number that holds on a loaded machine where wall time measures the contention."""
    import os

    opt = torch.optim.AdamW(model.parameters(), lr=a.lr, weight_decay=1e-4)
    model.train()
    it = iter(tl)
    wall, cpu = [], []
    for k in range(a.time_steps + 2):
        t0, c0 = time.perf_counter(), time.process_time()
        try:
            batch = next(it)
        except StopIteration:
            it = iter(tl)
            batch = next(it)
        x, seg, post, heat = (t.to(device) for t in batch[:4])
        depth = batch[5].to(device) if v2 else None
        # As the training loop: bf16 autocast on the GPU.
        with torch.autocast(device, dtype=torch.bfloat16, enabled=device == "cuda"):
            out_ = model(x)
        ls = losses([o.float() for o in out_], seg, post, heat, depth, weights)
        opt.zero_grad(set_to_none=True)
        sum(ls).backward()
        opt.step()
        if device == "cuda":
            torch.cuda.synchronize()
        if k >= 2:
            wall.append(time.perf_counter() - t0)
            cpu.append(time.process_time() - c0)
    wall.sort()
    per_epoch = len(tl)
    med = wall[len(wall) // 2]
    print(json.dumps({
        "arch": a.arch, "device": device, "batch": a.batch, "steps_timed": len(wall),
        "threads": torch.get_num_threads(), "workers": a.workers, "cpus": len(os.sched_getaffinity(0)),
        "step_s_median": round(med, 3), "step_s_mean": round(sum(wall) / len(wall), 3),
        "process_cpu_s_per_step": round(sum(cpu) / len(cpu), 3),
        "loader_in_process": a.workers == 0,
        "steps_per_epoch": per_epoch, "epochs": a.epochs,
        "projected_wall_hours": round(sum(wall) / len(wall) * per_epoch * a.epochs / 3600, 1),
        "projected_cpu_hours": round(sum(cpu) / len(cpu) * per_epoch * a.epochs / 3600, 1),
        "loadavg_1m": os.getloadavg()[0],
        # The peak the run needs on the GPU (the VRAM check before a launch adds headroom).
        **({"cuda_peak_gib": round(torch.cuda.max_memory_allocated() / 2**30, 2)} if device == "cuda" else {}),
    }), flush=True)


if __name__ == "__main__":
    main()
