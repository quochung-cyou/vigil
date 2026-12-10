#!/usr/bin/env python3
"""Full-wave radio channel of the care-home wing at the E-Call frequency.

3D FDTD (Yee) of Maxwell's equations at 869.225 MHz, the centre of the EU
social-alarm band 869.200-869.250 MHz (ETSI EN 300 220-3-1 V2.1.1, Table 1).
PLAN section 7.6 asks for full-wave radio with walls from ITU-R P.2040 and no
path-loss formulas; this is that, for the pendant link.

By reciprocity the receiver (each apartment's Room Compute Unit antenna, a
vertical short dipole) is the source: one run gives the field everywhere, i.e.
the channel from every possible pendant position to that receiver. The output
is the path gain map PG(x) = P_rx / P_tx between an isotropic, randomly
polarised pendant antenna at x and the receiver dipole, on three heights:
0.15 m (a person lying on the floor), 0.6 m (in bed or seated), 1.2 m (chest,
standing).

Input: one record of what the solve reads and nothing else, written by
vigil_radio_inputs (vigil_ecall::radio_inputs) from the wing's layout, in
whole millimetres: every wall with its material, its form (solid, or a stud
wall's boards) and its material's thickness, from the construction the layout
gives it, every opening with, where the layout gives it one, its door leaf's
box in this set (door::leaf_box: every leaf at its night rest angle, and each
apartment's one leaf without a rest closed in the closed set and open in the
open set), the beds, the
ceiling height, each apartment's receiver antenna in wing coordinates
(vigil_hw::room::INSTALL.antenna placed), and the numbers the grid is
rasterised with (slabs, bed sheet, the narrowest wall in cells). The grid is
built from the record only; --check confirms every key is read. Its sha256 is
the layout fingerprint; the manifest records it ("radioInputs") with the
per-apartment fingerprints and the interior-door state, so a reader can check
a map against the wing it runs (vigil_ecall::radio_inputs::check_channel_set).

Materials [S]: ITU-R P.2040-4 (09/2025) Table 3, eps' = a f^b, sigma = c f^d
(f in GHz). Concrete and plasterboard are fitted for 1-100 GHz; 0.869 GHz is a
13 % extrapolation below the range [D]. Assignment of materials to the
layout's walls, doors, slabs and beds is a design decision [D], made in
vigil_ecall::radio_inputs; the rules' text (materialRules, with what is not
modelled) comes in the record's fingerprints file and is written to the output.

Numerics [D]: 2.5 cm cells (lambda0/13.8 in air, lambda/6 in concrete),
Courant number 0.99, a 16-cell graded matched absorbing layer (sigma_m =
sigma mu0/eps0, cubic grading), 420 periods to steady state, DFT over the last
40. Convergence is checked by comparing the DFT of periods 340-380 with
380-420 and written to the output.

  python3 tools/radio/fdtd869.py --check --device cpu --threads 4
      validation: free space 1/r, slab vs analytic, a record's cells, the memory
      estimate against the measured peak, provenance, the GPU gates, the watchdog, faults,
      resume (--quick: all but the two FDTD solves)
  python3 tools/radio/fdtd869.py --estimate --inputs FILE [--commit SHA]
      the record's grid and memory estimate (and the commit, checked), nothing solved

One record per interior-door state, then one run per door state and receiver
polarisation, four runs one after another, each at the commit of main they solve
(tools/radio/solve_sets.sh runs them):

  (cd code && cargo run --release -p vigil-ecall --bin vigil_radio_inputs -- --wing \\
      ../fixtures/wing/layout.json --interior-doors open --out target-devices/out/radio_inputs.open.json)
  python3 tools/radio/fdtd869.py --inputs code/target-devices/out/radio_inputs.open.json --device cuda \\
      --commit SHA --out code/target-devices/out/radio-open
  python3 tools/radio/fdtd869.py --inputs code/target-devices/out/radio_inputs.open.json --device cuda \\
      --commit SHA --out code/target-devices/out/radio-open-h --source-axis 0.70710678,0.70710678,0 --tag h
      the cross-polar case: the receiver's meander antenna stands upright in the
      room node (vigil_hw::room, TI SWRR160), so it is mostly vertical; its
      horizontal part lies along the unit's face, (0.707, 0.707, 0)
  and the same with --interior-doors closed, into radio-closed and radio-closed-h.

--device is required: cpu (--threads N; at nice 19 on a shared machine) or cuda.
With cuda the solve runs on --gpu (an nvidia-smi index or UUID), alongside the
GPU's other jobs. Before each receiver a gate samples nvidia-smi every 5 s [D]:
  --gpu-gate vram (the default): until memory.free holds the grid's estimate
      (grid_bytes, printed) + 4 GiB; utilisation is never looked at;
  --gpu-gate idle: until 120 s of samples all show at most 5 % utilisation with
      that much free.
After --gpu-wait-max-s without it, exit 3 ("... within the bound; resumable").
Each receiver's measured peak (torch.cuda.max_memory_allocated) is recorded
beside the estimate (peakVramBytes, estimatedBytes).

Bounded waits (cuda): a watchdog thread reads a heartbeat that the step loop
updates (the loop waits for the GPU every 10 steps). With no progress for
max(600 s, 20 x the median step so far) [D], or on a CUDA error, the solver
reads the kernel log since the receiver started for Xid lines and records the
fault (the lines, the time, its pid) in --out/xid.log, and in the manifest's
"faults" once that receiver has been solved. It then retries that receiver once
in a fresh process: it re-executes itself with --retry-of <apt>, and resume
skips the finished receivers. A second fault on it exits 4 ("Xid/fault repeated
on <apt>; stopped — report and wait"); a stall outside any receiver (CUDA's own
start) exits 5. No other process is ever touched.

A run resumes: a receiver already in --out/manifest.json for the same layout
fingerprint, solver bytes, dx, periods, source axis and tag, whose map file
still has its sha256, is not solved again.

Provenance: the manifest names committed paths only, so the chain from a committed
layout to the record to the maps repeats from the repository alone. The command keeps
file names only; radioInputs names the record by the path the data patch commits it at
(docs/devices/radio_channel/radio_inputs.<open|closed>.json) with its sha256, and the
record's source: the committed wing file it was made from, its sha256 and the command.
"inputs" gives each input by its path from the repository root and its sha256 (the
record and its fingerprints file); whether those are committed with those bytes is a
test on the committed tree, not asked of git here: this tool runs no git. The wing file
is tied to the maps by the record's fingerprint, rebuilt from its geometry (link.rs
Manifest::check_layout), not by its bytes.
A solve needs --commit SHA, the commit of main it runs at (a full commit id; "+wip" or
any other value is refused), and records it as "commit"; --draft (a development run)
records "draft": true and no commit. A solve refuses a record whose source file is not
in this checkout with the bytes the record was made from.

Outputs (per receiver): <apt>.f32 (3 x ny x nx float32 path gain, dB) and
manifest.json (grid, materials, receivers, convergence, radioInputs, inputs,
faults, command, commit), plus the record and its fingerprints file, copied under
the committed file name.
"""
import argparse
import collections
import ctypes
import hashlib
import json
import math
import os
import shutil
import statistics
import subprocess
import sys
import tempfile
import threading
import time
from types import SimpleNamespace

import numpy as np
import torch

C0 = 299_792_458.0
MU0 = 4e-7 * math.pi
EPS0 = 1.0 / (MU0 * C0 * C0)
ETA0 = MU0 * C0
F0 = 869.225e6  # centre of 869.200-869.250 MHz (ETSI EN 300 220-3-1 Table 1)

# ITU-R P.2040-4 Table 3: (a, b, c, d) for eps' = a f^b, sigma = c f^d, f in GHz.
P2040 = {
    "concrete": (5.24, 0.0, 0.0462, 0.7822),
    "plasterboard": (2.73, 0.0, 0.0085, 0.9395),
    "wood": (1.99, 0.0, 0.0047, 1.0718),
    "glass": (6.31, 0.0, 0.0036, 1.3394),
}

HEIGHTS = (0.15, 0.6, 1.2)

# The record (vigil_ecall::radio_inputs::FORMAT) and its copy in --out.
INPUTS_FORMAT = 2
# A wall's form (vigil_ecall::radio_inputs::Modelled) and its rank where walls meet: a solid
# wall runs through, a stud wall's boards stop at its face (the record's "where walls meet").
WALL_RANK = {"boards": 0, "solid": 1}
# Where the data patch commits a set's record (and its fingerprints file beside it); the
# solver keeps a copy under its file name in --out.
COMMITTED_RECORD = "docs/devices/radio_channel/radio_inputs.{doors}.json"

# The GPU gates [D]: vram waits for room beside the GPU's other jobs; idle for a GPU nobody uses.
GPU_GATES = ("vram", "idle")
GPU_QUERY = {"vram": "memory.free", "idle": "utilization.gpu,memory.free"}
GPU_IDLE_UTIL_PCT = 5
GPU_SAMPLE_S = 5
GPU_WINDOW_S = 120
GIB = 1 << 30
MIB = 1 << 20
GPU_MARGIN_BYTES = 4 * GIB  # the CUDA context and the caching allocator's slack, beyond grid_bytes

# Bounded waits [D]: a stall is no progress for max(STALL_FLOOR_S, STALL_STEPS x the median step).
STALL_FLOOR_S = 600.0
STALL_STEPS = 20
SYNC_EVERY = 10  # on cuda the step loop waits for the GPU every 10 steps, so the heartbeat follows the GPU
EXIT_GPU_BUSY, EXIT_FAULT_REPEATED, EXIT_STALL = 3, 4, 5


def material(name, f_hz=F0):
    a, b, c, d = P2040[name]
    f = f_hz / 1e9
    return a * f**b, c * f**d


def sha256(path):
    h = hashlib.sha256()
    with open(path, "rb") as fh:
        for chunk in iter(lambda: fh.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


class Grid:
    """Uniform Yee grid on the GPU; all fields share the shape (nx, ny, nz)."""

    def __init__(self, shape, dx, device, npml=16):
        self.nx, self.ny, self.nz = shape
        self.dx = dx
        self.dt = 0.99 * dx / (C0 * math.sqrt(3.0))
        self.dev = device
        f = lambda: torch.zeros(shape, dtype=torch.float32, device=device)
        self.Ex, self.Ey, self.Ez, self.Hx, self.Hy, self.Hz = f(), f(), f(), f(), f(), f()
        self.eps_r = torch.ones(shape, dtype=torch.float32, device=device)
        self.sigma = torch.zeros(shape, dtype=torch.float32, device=device)
        self.pec = torch.zeros(shape, dtype=torch.bool, device=device)
        self.npml = npml

    def finalize(self):
        """Build update coefficients (materials + absorbing layer)."""
        n = self.npml
        m = 3.0
        smax = 0.8 * (m + 1) / (ETA0 * self.dx)

        def profile(N):
            i = torch.arange(N, dtype=torch.float32, device=self.dev)
            d = torch.clamp(torch.maximum(n - i, i - (N - 1 - n)), min=0) / n
            return smax * d**m

        px, py, pz = profile(self.nx), profile(self.ny), profile(self.nz)
        spml = torch.maximum(torch.maximum(px[:, None, None], py[None, :, None]), pz[None, None, :])
        eps = EPS0 * self.eps_r
        sig = self.sigma + spml * (eps / EPS0)  # matched layer scales with the local permittivity
        a = sig * self.dt / (2 * eps)
        self.Ca = (1 - a) / (1 + a)
        self.Cb = (self.dt / (eps * self.dx)) / (1 + a)
        sm = spml * MU0 / EPS0
        am = sm * self.dt / (2 * MU0)
        self.Da = (1 - am) / (1 + am)
        self.Db = (self.dt / (MU0 * self.dx)) / (1 + am)
        del spml, sig, eps, a, sm, am, px, py, pz

    def step(self):
        Ex, Ey, Ez, Hx, Hy, Hz = self.Ex, self.Ey, self.Ez, self.Hx, self.Hy, self.Hz
        Da, Db = self.Da, self.Db
        # H at (i+1/2, j+1/2, k+1/2) offsets; forward differences of E.
        Hx[:, :-1, :-1] = Da[:, :-1, :-1] * Hx[:, :-1, :-1] - Db[:, :-1, :-1] * (
            (Ez[:, 1:, :-1] - Ez[:, :-1, :-1]) - (Ey[:, :-1, 1:] - Ey[:, :-1, :-1]))
        Hy[:-1, :, :-1] = Da[:-1, :, :-1] * Hy[:-1, :, :-1] - Db[:-1, :, :-1] * (
            (Ex[:-1, :, 1:] - Ex[:-1, :, :-1]) - (Ez[1:, :, :-1] - Ez[:-1, :, :-1]))
        Hz[:-1, :-1, :] = Da[:-1, :-1, :] * Hz[:-1, :-1, :] - Db[:-1, :-1, :] * (
            (Ey[1:, :-1, :] - Ey[:-1, :-1, :]) - (Ex[:-1, 1:, :] - Ex[:-1, :-1, :]))
        Ca, Cb = self.Ca, self.Cb
        # E: backward differences of H.
        Ex[:, 1:, 1:] = Ca[:, 1:, 1:] * Ex[:, 1:, 1:] + Cb[:, 1:, 1:] * (
            (Hz[:, 1:, 1:] - Hz[:, :-1, 1:]) - (Hy[:, 1:, 1:] - Hy[:, 1:, :-1]))
        Ey[1:, :, 1:] = Ca[1:, :, 1:] * Ey[1:, :, 1:] + Cb[1:, :, 1:] * (
            (Hx[1:, :, 1:] - Hx[1:, :, :-1]) - (Hz[1:, :, 1:] - Hz[:-1, :, 1:]))
        Ez[1:, 1:, :] = Ca[1:, 1:, :] * Ez[1:, 1:, :] + Cb[1:, 1:, :] * (
            (Hy[1:, 1:, :] - Hy[:-1, 1:, :]) - (Hx[1:, 1:, :] - Hx[1:, :-1, :]))
        if self.pec_any:
            Ex.masked_fill_(self.pec, 0.0)
            Ey.masked_fill_(self.pec, 0.0)
            Ez.masked_fill_(self.pec, 0.0)


def run_cw(grid, src, steps, dft_windows, slices_k, axis=(0.0, 0.0, 1.0), beat=None):
    """Drive a soft point source along `axis` (a unit vector; the default is the
    vertical dipole, Ez); return the DFT of |E|^2 components on z-slices for each
    window [(start, end)] of steps. `beat` (a Heartbeat) is told of every step; on
    the GPU the loop then waits for it every SYNC_EVERY steps, so the beat is the GPU's."""
    grid.pec_any = bool(grid.pec.any())
    cuda = grid.dev.type == "cuda"
    w = 2 * math.pi * F0
    period = 1.0 / F0
    ramp = 10 * period
    i, j, k = src
    acc = {win: [torch.zeros((3, grid.nx, grid.ny), dtype=torch.complex64, device=grid.dev) for _ in slices_k]
           for win in dft_windows}
    for n in range(steps):
        t = n * grid.dt
        env = 0.5 * (1 - math.cos(math.pi * min(t / ramp, 1.0)))
        drive = env * math.sin(w * t)
        if axis[0]:
            grid.Ex[i, j, k] += axis[0] * drive
        if axis[1]:
            grid.Ey[i, j, k] += axis[1] * drive
        if axis[2]:
            grid.Ez[i, j, k] += axis[2] * drive
        grid.step()
        for (a, b), slots in acc.items():
            if a <= n < b:
                ph = complex(math.cos(w * t), -math.sin(w * t))
                for s, kk in enumerate(slices_k):
                    slots[s][0] += grid.Ex[:, :, kk] * ph
                    slots[s][1] += grid.Ey[:, :, kk] * ph
                    slots[s][2] += grid.Ez[:, :, kk] * ph
        if beat is not None:
            if not cuda:
                beat.tick()
            elif n % SYNC_EVERY == SYNC_EVERY - 1:
                torch.cuda.synchronize(grid.dev)  # releases the GIL: a hung GPU blocks here, and the watchdog still runs
                beat.tick(SYNC_EVERY)
    out = {}
    for win, slots in acc.items():
        n = win[1] - win[0]
        out[win] = [((s.abs() ** 2).sum(dim=0) * (2.0 / n) ** 2).cpu().numpy() for s in slots]
    return out


def periods_to_steps(grid, periods):
    return int(round(periods / F0 / grid.dt))


def slab_transmission_db(eps_r, sigma, d):
    """Plane-wave power transmission through a slab in air at normal incidence."""
    w = 2 * math.pi * F0
    ec = eps_r - 1j * sigma / (w * EPS0)
    n = np.sqrt(ec)
    k = w / C0 * n
    eta_r = 1 / n
    T = 1 / (np.cos(k * d) + 0.5j * (eta_r + 1 / eta_r) * np.sin(k * d))
    return 10 * math.log10(abs(T) ** 2)


# ----- the record (vigil_ecall::radio_inputs) -----------------------------------

def fingerprints_path(path):
    return path + ".fingerprints.json"


def validate_record(rec):
    """Refuse a record this solver cannot apply as written: its format and door state,
    unique ids (they name the maps and order the record), openings on walls it has, walls
    of a form it draws, and materials it has ITU-R P.2040-4 coefficients for (each other
    one named with what uses it)."""
    if rec["format"] != INPUTS_FORMAT or rec["interiorDoors"] not in ("open", "closed"):
        raise ValueError(f"record format {rec['format']!r}, interior doors {rec['interiorDoors']!r}; this solver reads "
                         f"format {INPUTS_FORMAT}, open or closed")
    for kind in ("walls", "openings", "beds", "apartments"):
        ids = [e["id"] for e in rec[kind]]
        if len(set(ids)) != len(ids):
            raise ValueError(f"two {kind} share an id")
    walls = {w["id"]: w for w in rec["walls"]}
    for o in rec["openings"]:
        if o["wallId"] not in walls:
            raise ValueError(f"{o['id']}: on {o['wallId']!r}, which the record has no wall for")
    for w in rec["walls"]:
        if w["modelledAs"] not in WALL_RANK:
            raise ValueError(f"{w['id']}: modelled as {w['modelledAs']!r}; this solver draws {', '.join(sorted(WALL_RANK))}")
    used = {rec["modelling"]["slabMaterial"]: ["the slabs"]}
    for w in rec["walls"]:
        used.setdefault(w["material"], []).append(w["id"])
    for o in rec["openings"]:
        if o.get("leaf") is not None:
            used.setdefault(o["leaf"]["material"], []).append(o["id"])
    unknown = {m: ids for m, ids in used.items() if m not in P2040}
    if unknown:
        raise ValueError("no ITU-R P.2040-4 coefficients here for " + "; ".join(
            f"{m} ({', '.join(ids)})" for m, ids in sorted(unknown.items())) + f"; this solver has {', '.join(P2040)}")


def load_inputs(path):
    """The record, its bytes and its fingerprints file; refused unless the record's
    sha256 is the fingerprints file's layoutFingerprint."""
    raw = open(path, "rb").read()
    fps = json.load(open(fingerprints_path(path)))
    have = hashlib.sha256(raw).hexdigest()
    if fps.get("layoutFingerprint") != have:
        raise ValueError(f"{path}: sha256 {have}, but {fingerprints_path(path)} has layoutFingerprint "
                         f"{fps.get('layoutFingerprint')}: write both with vigil_radio_inputs")
    rec = json.loads(raw)
    validate_record(rec)
    if rec["interiorDoors"] != fps.get("interiorDoors") or not fps.get("materialRules"):
        raise ValueError(f"{path}: interior doors {rec['interiorDoors']}, its fingerprints file says {fps.get('interiorDoors')}"
                         f" (and must hold the material rules)")
    if not all(isinstance((fps.get("source") or {}).get(k), str) for k in ("recording", "sha256", "command")):
        raise ValueError(f"{fingerprints_path(path)} names no source: written before sources were recorded; "
                         f"rewrite it with vigil_radio_inputs")
    return raw, rec, fps


# ----- provenance: the manifest names committed paths only ---------------------------------

def command_line(argv):
    """The command as the manifest records it: every path cut to its file name, so it names
    no directory of the machine that ran it."""
    return " ".join(os.path.basename(a) if os.sep in a else a for a in argv)


def radio_inputs_block(fps):
    """The manifest's radioInputs: the record by the path the data patch commits it at, with
    its sha256 (its layout fingerprint) and fingerprints, and the record's own source (the
    committed wing recording it was made from, and the command)."""
    return {"file": COMMITTED_RECORD.format(doors=fps["interiorDoors"]), "sha256": fps["layoutFingerprint"],
            "layoutFingerprint": fps["layoutFingerprint"], "apartmentFingerprints": fps["apartmentFingerprints"],
            "interiorDoors": fps["interiorDoors"], "source": fps["source"]}


def manifest_inputs(fps, fingerprints_sha256):
    """The maps' inputs, {path from the repository root: sha256}: the record and its fingerprints
    file at the paths the data patch commits them. A test on the committed tree holds each to
    its bytes; nothing here asks git. The wing file is not one: the maps are tied to its
    geometry by the record's fingerprint (link.rs Manifest::check_layout rebuilds the record from
    a wing file), not to the file's bytes; the fingerprints file's source names it."""
    record = COMMITTED_RECORD.format(doors=fps["interiorDoors"])
    return {record: fps["layoutFingerprint"], fingerprints_path(record): fingerprints_sha256}


def not_a_repository_path(path):
    """A path no commit holds: absolute, outside the checkout, or in a build or output directory."""
    parts = path.split("/")
    return os.path.isabs(path) or ".." in parts or parts[0] == "out" or parts[:2] == ["code", "target"] \
        or any(p.startswith("target-") or p == "out" for p in parts)


def uncommitted_paths(manifest):
    """The paths a manifest names that are not committed ones: a directory in the command,
    a record anywhere but its committed path, a source or an input that is not a repository path."""
    bad = [t for t in manifest["command"].split() if os.sep in t]
    ri = manifest["radioInputs"]
    if ri["file"] != COMMITTED_RECORD.format(doors=ri["interiorDoors"]):
        bad.append(ri["file"])
    for path in (ri["source"]["recording"], *manifest.get("inputs", {})):
        if not_a_repository_path(path) and path not in bad:
            bad.append(path)
    return bad


def source_problem(root, source):
    """Why a record's source is not a file of this checkout with the bytes the record was made
    from (None if it is). Whether it is committed so is the committed tree's test (the
    committed source regenerates the committed record), not git's answer at run time."""
    path = source.get("recording", "")
    if not path or not_a_repository_path(path):
        return f"the record was made from {path!r}, which is not a file of this repository"
    full = os.path.join(root, path)
    if not os.path.isfile(full) or sha256(full) != source.get("sha256"):
        return f"{path} is not the file the record was made from (its sha256 differs, or it is missing)"
    return None


HEX = frozenset("0123456789abcdef")


def commit_problem(commit):
    """Why --commit cannot be the commit of main a solve records (None if it can): exactly 40
    lowercase hex digits, a full commit id as git prints it (N-29's R2, the rule of
    tools/provenance/stamp_vectors.json). Empty (a failed command substitution), a working tree's
    mark (+wip, -dirty), a short id, upper case or a name are refused."""
    if commit == "":
        return "the commit is empty (a failed command substitution?)"
    if len(commit) != 40 or not set(commit) <= HEX:
        mark = " (it marks a working tree)" if commit.endswith(("+wip", "-dirty")) else ""
        return f"{commit!r} is not a full commit id, 40 lowercase hex digits{mark}; solve at a commit of main"
    return None


def whole_mm(m, what):
    """A length set in metres (the cell, the pad) as whole millimetres; refused unless it is one,
    so the grid's origin and a receiver's cell are integer arithmetic on the record's millimetres."""
    n = round(m * 1000)
    if abs(m * 1000 - n) > 1e-6:
        raise ValueError(f"{what} {m} m is not a whole number of millimetres")
    return int(n)


def geometry_mm(rec, dx, pad=0.5, npml=16):
    """Grid shape, origin (cell 0's corner) and cell, the last two in whole millimetres, all in
    integers from the record's millimetres: the walls' extent plus `pad`, the floor and ceiling
    slabs (the record's) plus 100 mm, and the absorbing layer."""
    d, p = whole_mm(dx, "the cell (--dx)"), whole_mm(pad, "the pad")
    walls = rec["walls"]
    slab = rec["modelling"]["slabMm"]
    xs = [q[0] for w in walls for q in (w["aMm"], w["bMm"])]
    ys = [q[1] for w in walls for q in (w["aMm"], w["bMm"])]
    lo = (min(xs) - p, min(ys) - p, -slab - 100)
    hi = (max(xs) + p, max(ys) + p, rec["ceilingMm"] + slab + 100)
    shape = tuple(-(-(h - l) // d) + 2 * npml for l, h in zip(lo, hi))
    return shape, tuple(l - npml * d for l in lo), d


def geometry(rec, dx, pad=0.5, npml=16):
    """Grid shape, origin (cell 0's corner, m: geometry_mm's whole millimetres) and ceiling height."""
    shape, origin_mm, _ = geometry_mm(rec, dx, pad, npml)
    return shape, tuple(o / 1000 for o in origin_mm), rec["ceilingMm"] / 1000


def wall_cells(w, dx, modelling):
    """A wall's width in cells [D]: the thickness of its material (a solid wall's layer, a
    stud wall's boards together) in whole cells, rounded half up, and never under the
    record's narrowest wall: max(narrowest, round(material / dx)). A 0.12 m solid wall is 5
    cells at 2.5 cm wherever it sits; two 12.5 mm boards are 1."""
    return max(modelling["minWallWidthCells"], math.floor(w["materialMm"] / 1000 / dx + 0.5))


def wall_band(w, X, Y, dx, modelling):
    """A record wall in plan: (inside, t, nrm, L), t along it from `a`, nrm across it (to its
    left); inside is 0 <= t <= L and the wall's cells centred on its line, nrm in [-W/2, W/2)
    for W = wall_cells x dx, so the count across is fixed however the wall sits on the grid
    [D]. X, Y are float64 cell centres, and the interval is biased 1 nm so a centre exactly
    on its edge is decided the same way every time."""
    ax, ay = w["aMm"][0] / 1000, w["aMm"][1] / 1000
    bx, by = w["bMm"][0] / 1000, w["bMm"][1] / 1000
    L = math.hypot(bx - ax, by - ay)
    ux, uy = (bx - ax) / L, (by - ay) / L
    t = (X - ax) * ux + (Y - ay) * uy
    nrm = -(X - ax) * uy + (Y - ay) * ux
    half = wall_cells(w, dx, modelling) * dx / 2
    inside = (t >= 0) & (t <= L) & (nrm >= -half - 1e-9) & (nrm < half - 1e-9)
    return inside, t, nrm, L


def in_box(X, Y, centre_mm, size_mm, yaw_mrad, dx):
    """Plan cells whose centre lies in a box (centre, [length, width], yaw: a bed's footprint,
    a leaf); a box narrower than a cell keeps the nearest layer of cells across it, one."""
    cx, cy = centre_mm[0] / 1000, centre_mm[1] / 1000
    sx, sy = size_mm[0] / 1000, size_mm[1] / 1000
    c, s = math.cos(yaw_mrad / 1000), math.sin(yaw_mrad / 1000)
    lx = (X - cx) * c + (Y - cy) * s
    ly = -(X - cx) * s + (Y - cy) * c
    across = (ly >= -dx / 2 - 1e-9) & (ly < dx / 2 - 1e-9) if sy < dx else ly.abs() <= sy / 2
    return (lx.abs() <= sx / 2) & across


def build(rec, dx, device, pad=0.5):
    """The grid of a record: slabs, walls with their openings, the layout's door leaves, beds.

    A wall is a fixed number of cells across (wall_cells), centred on its line, from floor
    to ceiling except in its own openings. Order-free (the record's "where walls meet"
    rule): where walls overlap, a solid wall wins over a stud wall's boards (WALL_RANK), so
    the stud wall stops at its face, and an opening never clears another wall. A leaf (its
    box in this set) fills what no wall covers; an opening without one is air."""
    npml = 16
    m = rec["modelling"]
    slab = m["slabMm"] / 1000
    shape, origin_mm, dx_mm = geometry_mm(rec, dx, pad, npml)
    (ox, oy, oz), hz = (o / 1000 for o in origin_mm), rec["ceilingMm"] / 1000
    nx, ny, nz = shape
    g = Grid(shape, dx, device, npml)
    g.origin_mm, g.dx_mm = origin_mm, dx_mm  # the receivers' cells are found on these (receiver_cell)
    xc = ox + (torch.arange(nx, device=device, dtype=torch.float32) + 0.5) * dx
    yc = oy + (torch.arange(ny, device=device, dtype=torch.float32) + 0.5) * dx
    zi = lambda z: int(round((z - oz) / dx))
    # Slabs.
    ec, sc = material(m["slabMaterial"])
    k_floor0, k_floor1 = zi(-slab), zi(0.0)
    k_ceil0, k_ceil1 = zi(hz), zi(hz + slab)
    for k0, k1 in ((k_floor0, k_floor1), (k_ceil0, k_ceil1)):
        g.eps_r[:, :, k0:k1] = ec
        g.sigma[:, :, k0:k1] = sc
    kw0, kw1 = zi(0.0), zi(hz)
    X, Y = torch.meshgrid(xc, yc, indexing="ij")
    # Walls and leaves are placed on float64 centres (a fixed count of cells across); beds on float32.
    cen64 = lambda o, n: o + (torch.arange(n, device=device, dtype=torch.float64) + 0.5) * dx
    X64, Y64 = torch.meshgrid(cen64(ox, nx), cen64(oy, ny), indexing="ij")
    openings = {}
    for o in rec["openings"]:
        openings.setdefault(o["wallId"], []).append(o)
    # Wall cells per (rank, material): stud walls' boards rank 0, solid walls 1.
    solid = {}
    leaves = {}
    for w in rec["walls"]:
        inside, t, nrm, L = wall_band(w, X64, Y64, dx, m)
        cut = torch.zeros_like(inside)
        cuts = []
        for o in openings.get(w["id"], []):
            a0, a1 = o["offsetMm"] / 1000, o["offsetMm"] / 1000 + o["widthMm"] / 1000
            kz0, kz1 = zi(o["sillMm"] / 1000), zi(o["sillMm"] / 1000 + o["heightMm"] / 1000)
            sel = inside & (t >= a0) & (t <= a1)
            if bool((sel & cut).any()):
                raise ValueError(f"{w['id']}: {o['id']} overlaps another opening of the wall")
            cut |= sel
            cuts.append((sel, kz0, kz1))
            lf = o.get("leaf")
            if lf is not None:
                lz0, lz1 = zi(lf["zMm"][0] / 1000), zi(lf["zMm"][1] / 1000)
                mask = leaves.setdefault(lf["material"], torch.zeros(shape, dtype=torch.bool, device=device))
                c3 = in_box(X64, Y64, lf["centreMm"], lf["sizeMm"], lf["yawMrad"], dx).nonzero(as_tuple=False)
                mask[c3[:, 0], c3[:, 1], max(kw0, lz0):min(kw1, lz1)] = True
        s = solid.setdefault((WALL_RANK[w["modelledAs"]], w["material"]), torch.zeros(shape, dtype=torch.bool, device=device))
        c = (inside & ~cut).nonzero(as_tuple=False)
        s[c[:, 0], c[:, 1], kw0:kw1] = True
        for sel, kz0, kz1 in cuts:
            c2 = sel.nonzero(as_tuple=False)
            s[c2[:, 0], c2[:, 1], kw0:max(kw0, kz0)] = True
            s[c2[:, 0], c2[:, 1], min(kw1, max(kw0, kz1)):kw1] = True
    for name, mask in sorted(leaves.items()):  # leaves under every wall
        e, s = material(name)
        g.eps_r[mask] = e
        g.sigma[mask] = s
    for (_, name), mask in sorted(solid.items()):  # solid walls last: they run through
        e, s = material(name)
        g.eps_r[mask] = e
        g.sigma[mask] = s
    del solid, leaves
    # Beds: steel frame sheet.
    kb0, kb1 = zi(m["bedSheetMm"][0] / 1000), zi(m["bedSheetMm"][1] / 1000)
    for b in rec["beds"]:
        cc = in_box(X, Y, b["centreMm"], b["sizeMm"], b["yawMrad"], dx).nonzero(as_tuple=False)
        g.pec[cc[:, 0], cc[:, 1], kb0:kb1] = True
    del X, Y, X64, Y64
    g.finalize()
    g.origin = (ox, oy, oz)
    return g


def receiver_cell(g, apt):
    """The source cell of an apartment's receiver, and its position in metres. The cell is integer
    arithmetic on whole millimetres, (receiver - origin) // cell (g.origin_mm, g.dx_mm), with no
    float division: a receiver exactly on a cell face belongs to the cell above, on every machine."""
    cell = tuple((r - o) // g.dx_mm for r, o in zip(apt["receiverMm"], g.origin_mm))
    return cell, tuple(v / 1000 for v in apt["receiverMm"])


def map_name(apt, tag):
    """An apartment's map file: <apartment id>[.<tag>].f32."""
    return f"{apt['id']}.{tag}.f32" if tag else f"{apt['id']}.f32"


# ----- memory, the GPU gates -------------------------------------------------------

def grid_bytes(shape, n_windows=2, n_heights=len(HEIGHTS)):
    """A conservative peak memory of one solve on this grid shape, 89 bytes a cell plus the
    DFT accumulators. Grid holds 12 float32 arrays (six field components, eps_r, sigma, Ca,
    Cb, Da, Db) and one bool (pec): 49 B; finalize() adds 6 float32 temporaries (the matched
    layer's profile, eps, sig, a, sm, am): 73 B at its peak; step()'s full-size temporaries
    count 4 float32 more, on top, though they never live beside finalize()'s. build()'s three
    bool masks are freed before finalize(). run_cw's accumulators are complex64, three
    components per height per window."""
    nx, ny, nz = shape
    cells = nx * ny * nz
    return cells * (4 * 12 + 1 + 4 * 6 + 4 * 4) + 8 * 3 * nx * ny * n_heights * n_windows


class PeakMemory:
    """The peak memory of what runs inside `with`: CUDA's allocator peak on the GPU; on the
    CPU the rise of the resident set's high-water mark (Linux /proc: clear_refs resets it)."""

    def __init__(self, device):
        self.cuda = device.type == "cuda"

    @staticmethod
    def _status(key):
        for line in open("/proc/self/status"):
            if line.startswith(key + ":"):
                return int(line.split()[1]) * 1024
        raise OSError(f"/proc/self/status has no {key}")

    def __enter__(self):
        if self.cuda:
            torch.cuda.synchronize()
            torch.cuda.reset_peak_memory_stats()
            self.base = torch.cuda.memory_allocated()
        else:
            with open("/proc/self/clear_refs", "w") as fh:
                fh.write("5")
            self.base = self._status("VmRSS")
        return self

    def __exit__(self, *exc):
        if self.cuda:
            torch.cuda.synchronize()
            self.peak = torch.cuda.max_memory_allocated() - self.base
        else:
            self.peak = self._status("VmHWM") - self.base
        return False


def gpu_idle_ok(line, need_bytes):
    """One nvidia-smi sample, "utilization.gpu, memory.free" (%, MiB; --format=csv,noheader,nounits):
    (idle, why). Idle: at most GPU_IDLE_UTIL_PCT busy and need_bytes + GPU_MARGIN_BYTES free."""
    parts = [p.strip() for p in line.strip().split(",")]
    if "\n" in line.strip() or len(parts) != 2 or not all(p.isdigit() for p in parts):
        return False, f"unreadable nvidia-smi sample {line.strip()!r}"
    util, free = int(parts[0]), int(parts[1]) * MIB
    if util > GPU_IDLE_UTIL_PCT:
        return False, f"{util} % busy"
    if free < need_bytes + GPU_MARGIN_BYTES:
        return False, f"{free / GIB:.1f} GiB free, {(need_bytes + GPU_MARGIN_BYTES) / GIB:.1f} GiB needed"
    return True, f"{util} %, {free / GIB:.1f} GiB free"


def gpu_free_ok(line, need_bytes):
    """One nvidia-smi sample of "memory.free" alone (MiB): (room, why). The VRAM gate's rule:
    need_bytes + GPU_MARGIN_BYTES free; how busy the GPU is never enters."""
    s = line.strip()
    if not s.isdigit():
        return False, f"unreadable nvidia-smi sample {s!r}"
    free = int(s) * MIB
    if free < need_bytes + GPU_MARGIN_BYTES:
        return False, f"{free / GIB:.1f} GiB free, {(need_bytes + GPU_MARGIN_BYTES) / GIB:.1f} GiB needed"
    return True, f"{free / GIB:.1f} GiB free"


def wait_for_gpu(gate, sample, need_bytes, max_wait_s, clock=time.monotonic, sleep=time.sleep, log=None, mark=None):
    """Sample every GPU_SAMPLE_S until the gate passes (True), or give up when the next sample
    would pass max_wait_s (False). vram passes on the first sample with room; idle once
    GPU_WINDOW_S of consecutive samples are all idle. `mark` is called at every sample (the
    watchdog's heartbeat)."""
    if gate == "idle" and max_wait_s < GPU_WINDOW_S:
        raise ValueError(f"a wait of {max_wait_s} s cannot hold a {GPU_WINDOW_S} s idle window")
    rule = gpu_free_ok if gate == "vram" else gpu_idle_ok
    start = clock()
    run_from = None
    last_kind = None
    while True:
        now = clock()
        if mark:
            mark()
        ok, why = rule(sample(), need_bytes)
        if ok:
            if run_from is None:
                run_from = now
            if gate == "vram" or now - run_from >= GPU_WINDOW_S:
                return True
        else:
            # Said once per change of reason, not every sample.
            kind = "busy" if why.endswith("busy") else "memory" if why.endswith("needed") else "unreadable"
            if log and (run_from is not None or kind != last_kind):
                log(f"GPU not ready at {now - start:.0f} s: {why}")
            run_from = None
            last_kind = kind
        if now - start + GPU_SAMPLE_S > max_wait_s:
            return False
        sleep(GPU_SAMPLE_S)


def nvidia_smi_sample(gpu, query):
    """One nvidia-smi sample of `query` (a failed query passes no gate)."""
    try:
        p = subprocess.run(["nvidia-smi", f"--query-gpu={query}", "--format=csv,noheader,nounits", "-i", gpu],
                           capture_output=True, text=True, timeout=30)
    except subprocess.TimeoutExpired:
        return "nvidia-smi timed out"
    return p.stdout if p.returncode == 0 else f"nvidia-smi exit {p.returncode}: {p.stderr.strip()}"


def require_gpu(gate, gpu, need_bytes, max_wait_s, mark=None):
    """The gate before a GPU solve, or exit 3."""
    what = "room" if gate == "vram" else f"{GPU_WINDOW_S} s idle (<= {GPU_IDLE_UTIL_PCT} %)"
    print(f"GPU {gpu}: {gate} gate, waiting for {what} with {(need_bytes + GPU_MARGIN_BYTES) / GIB:.1f} GiB free "
          f"(estimate {need_bytes / 1e9:.1f} GB + {GPU_MARGIN_BYTES / GIB:.0f} GiB), at most {max_wait_s:.0f} s", flush=True)
    log = lambda m: print(m, flush=True)
    if shutil.which("nvidia-smi") is None:
        print("no nvidia-smi: the GPU's memory cannot be checked, so it is not used", file=sys.stderr)
        sys.exit(2)
    if not wait_for_gpu(gate, lambda: nvidia_smi_sample(gpu, GPU_QUERY[gate]), need_bytes, max_wait_s, log=log, mark=mark):
        print(f"GPU {'memory not free' if gate == 'vram' else 'not idle'} within the bound; resumable", file=sys.stderr, flush=True)
        sys.exit(EXIT_GPU_BUSY)


# ----- bounded waits and faults --------------------------------------------------------

class Heartbeat:
    """The solve's progress, written by the main thread and read by the watchdog: tick()
    per step (or per SYNC_EVERY steps at once), mark() for any other progress."""

    def __init__(self, clock=time.monotonic, keep=2000):
        self.clock = clock
        self.lock = threading.Lock()
        self.last = clock()
        self.steps = collections.deque(maxlen=keep)
        self.count = 0
        self.what = "starting"

    def mark(self, what=None):
        with self.lock:
            self.last = self.clock()
            if what is not None:
                self.what, self.count = what, 0

    def tick(self, steps=1):
        now = self.clock()
        with self.lock:
            self.steps.append((now - self.last) / steps)
            self.last = now
            self.count += steps

    def stalled(self):
        """(stalled, seconds without progress, the limit): no progress for
        max(STALL_FLOOR_S, STALL_STEPS x the median step so far)."""
        now = self.clock()
        with self.lock:
            limit = max(STALL_FLOOR_S, STALL_STEPS * statistics.median(self.steps)) if self.steps else STALL_FLOOR_S
            quiet = now - self.last
            return quiet > limit, quiet, limit


def start_watchdog(hb, on_stall, period_s=10.0):
    """A daemon thread that calls on_stall(quiet, limit) once the heartbeat has stalled."""
    def watch():
        while True:
            time.sleep(period_s)
            stalled, quiet, limit = hb.stalled()
            if stalled:
                on_stall(quiet, limit)
                return

    t = threading.Thread(target=watch, name="fdtd869-watchdog", daemon=True)
    t.start()
    return t


def iso(t):
    return time.strftime("%Y-%m-%dT%H:%M:%S%z", time.localtime(t))


def xid_lines(journal):
    """The kernel log's NVIDIA Xid lines."""
    return [line for line in journal.splitlines() if "Xid" in line]


def read_xid(since):
    """Xid lines in the kernel log since `since` (epoch s), and how they were read."""
    when = time.strftime("%Y-%m-%d %H:%M:%S", time.localtime(since))
    try:
        p = subprocess.run(["journalctl", "-k", "--no-pager", "--since", when], capture_output=True, text=True, timeout=60)
    except (OSError, subprocess.TimeoutExpired) as e:
        return [], f"journalctl failed: {e}"
    if p.returncode != 0:
        return [], f"journalctl exit {p.returncode}: {p.stderr.strip()[:300]}"
    return xid_lines(p.stdout), f"journalctl -k --since '{when}'"


def faults_of(out_dir, apartment):
    """The faults --out/xid.log records for an apartment (or "reference")."""
    path = os.path.join(out_dir, "xid.log")
    if not os.path.exists(path):
        return []
    return [e for e in map(json.loads, open(path).read().splitlines()) if e.get("apartment") == apartment]


def fault_action(retry_of, apartment):
    """After a fault: "retry" the receiver once in a fresh process, "stop" when this process
    is already its retry, "exit" when no receiver was being solved (nothing to retry)."""
    if apartment is None:
        return "exit"
    return "stop" if retry_of == apartment else "retry"


def retry_argv(argv, apartment):
    """This process's command line (interpreter options kept) as the retry of `apartment`."""
    out, skip = [], False
    for a in argv:
        if skip:
            skip = False
        elif a == "--retry-of":
            skip = True
        elif not a.startswith("--retry-of="):
            out.append(a)
    return out + ["--retry-of", apartment]


def on_fault(state, kind, error):
    """A CUDA error (main thread) or a stall (the watchdog): read the kernel log for Xid
    lines since the receiver started, record the fault, then retry the receiver once in a
    fresh process (exec, the same pid), or stop. Never returns; touches no other process."""
    with state.lock:  # one fault handler; a second caller waits here while the process ends
        apt = state.apartment
        xid, how = read_xid(state.started)
        entry = {"apartment": apt, "kind": kind, "error": error[:2000], "pid": os.getpid(), "time": iso(time.time()),
                 "since": iso(state.started), "xid": xid, "journal": how}
        print(f"fault on {apt or 'no receiver'} ({kind}): {error[:500]}; {len(xid)} Xid line(s) since {entry['since']}",
              file=sys.stderr, flush=True)
        for line in xid:
            print("  " + line, file=sys.stderr, flush=True)
        if state.out:
            with open(os.path.join(state.out, "xid.log"), "a") as fh:
                fh.write(json.dumps(entry) + "\n")
        action = fault_action(state.retry_of, apt)
        if action == "retry" and state.out:
            print(f"retrying {apt} once in a fresh process", file=sys.stderr, flush=True)
            sys.stdout.flush()
            os.execv(sys.executable, retry_argv(sys.orig_argv, apt))
        if action == "stop":
            print(f"Xid/fault repeated on {apt}; stopped — report and wait", file=sys.stderr, flush=True)
            os._exit(EXIT_FAULT_REPEATED)
        os._exit(EXIT_STALL)


# ----- resume -------------------------------------------------------------------------

RESUME_KEYS = ("layoutFingerprint", "toolSha256", "commit", "dxM", "periods", "sourceAxis", "tag")


def run_key(manifest):
    """What must be equal for a receiver of an earlier run to stand in this one (the commit too:
    one manifest, one commit of main for all its maps; a draft has none)."""
    return {"layoutFingerprint": (manifest.get("radioInputs") or {}).get("layoutFingerprint"),
            "toolSha256": manifest.get("toolSha256"), "commit": manifest.get("commit"), "dxM": manifest.get("dxM"),
            "periods": manifest.get("periods"), "sourceAxis": manifest.get("sourceAxis"), "tag": manifest.get("tag")}


def resumed_receivers(out_dir, key):
    """The receivers of out_dir/manifest.json that this run keeps: {apartment: entry} for the
    same run key whose map file still has its sha256. No manifest: none. A manifest of
    another run is refused (ValueError): its maps are not overwritten."""
    path = os.path.join(out_dir, "manifest.json")
    if not os.path.exists(path):
        return {}
    old = json.load(open(path))
    theirs = run_key(old)
    differ = [k for k in RESUME_KEYS if theirs[k] != key[k]]
    if differ:
        raise ValueError(f"{out_dir} holds another run (it differs in {', '.join(differ)}); give another --out")
    kept = {}
    for r in old.get("receivers", []):
        f = os.path.join(out_dir, r["file"])
        if os.path.exists(f) and sha256(f) == r["sha256"]:
            kept[r["apartment"]] = r
    return kept


def write_json(path, doc):
    """Whole or not at all: a killed run never leaves half a manifest."""
    tmp = path + ".tmp"
    with open(tmp, "w") as fh:
        json.dump(doc, fh, indent=1)
    os.replace(tmp, path)


# ----- validation ---------------------------------------------------------------------

EXAMPLE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "example")

# Losses the record's rules quote (the fingerprints file's materialRules): (rule, material,
# thickness in metres as the rule states it [D]). Each is slab_transmission_db at normal incidence.
QUOTED_LOSSES = [
    ("not modelled: window glass", "glass", 0.004),
    ("not modelled: window glass", "glass", 0.006),
    ("not modelled: window glass", "concrete", 0.12),
    ("not modelled: wooden furniture", "wood", 0.018),
    ("door leaves", "wood", 0.04),
]


def example(doors):
    """The test wing's record for a door state as vigil_radio_inputs wrote it (tools/radio/example,
    kept current by vigil-ecall's the_solvers_example_is_current), and its fingerprints file."""
    _, rec, fps = load_inputs(os.path.join(EXAMPLE, f"inputs-{doors}.json"))
    return rec, fps


class Cells:
    """A built grid read at points: its material by name (as float32 holds the values) or bed sheet."""

    def __init__(self, g):
        f32 = lambda v: float(np.float32(v))
        self.g = g
        self.names = {(f32(material(m)[0]), f32(material(m)[1])): m for m in P2040}
        self.names[(1.0, 0.0)] = "air"

    def cell(self, x, y, z):
        ox, oy, oz = self.g.origin
        return math.floor((x - ox) / self.g.dx), math.floor((y - oy) / self.g.dx), math.floor((z - oz) / self.g.dx)

    def at(self, x, y, z):
        i, j, k = self.cell(x, y, z)
        e, s = float(self.g.eps_r[i, j, k]), float(self.g.sigma[i, j, k])
        return self.names.get((e, s), f"{e}/{s}")

    def pec(self, x, y, z):
        return bool(self.g.pec[self.cell(x, y, z)])


def check_record_path():
    """The example's wall, opening, leaf, junction, slab, bed and receiver cells land where
    expected in both door sets, and each modelling number changed in the record moves the
    cells it governs."""
    dx = 0.025
    cpu = torch.device("cpu")
    fails = []

    def expect(c, label, want):
        for (x, y, z), m, what in want:
            got = c.at(x, y, z)
            if got != m:
                fails.append(f"{label}: {what} at ({x}, {y}, {z}): {got}, expected {m}")

    # Points are cell centres (cells at -0.9 + 0.025 i in x, -1.9 + 0.025 j in y).
    for doors in ("closed", "open"):
        rec, _ = example(doors)
        with PeakMemory(cpu) as pm:
            g = build(rec, dx, cpu)
        if not within_estimate(f"the example's build ({doors})", pm, grid_bytes(geometry(rec, dx)[0], 0, 0)):
            fails.append(f"{doors}: the build's peak memory is over its estimate")
        c = Cells(g)
        expect(c, doors, [
            ((0.8125, 0.0375, 1.0), "concrete", "the wall's band, 3.75 cm off its centre line"),
            ((0.8125, -0.0625, 1.0), "concrete", "the fifth cell of the 0.12 m wall on a cell face: 5 cells, [-6.25, 6.25) cm"),
            ((0.8125, 0.0625, 1.0), "air", "past the wall's 5 cells"),
            ((0.8125, -0.0875, 1.0), "air", "past the wall's 5 cells, the other side"),
            ((2.0125, 1.5875, 1.0), "plasterboard", "a stud wall on a cell face: its boards one cell, the one below its line"),
            ((2.0125, 1.6125, 1.0), "air", "a stud wall on a cell face: not the cell above its line"),
            ((0.4125, 0.0125, 1.0), "air", "the corridor door, which has no leaf in the layout"),
            ((0.4125, -0.0125, 1.0), "air", "the corridor door, the other side"),
            ((0.4125, 0.0375, 2.2125), "concrete", "above the door (2.05 m)"),
            ((2.0125, 0.0125, 1.4125), "air", "the window"),
            ((2.0125, 0.0125, 0.5125), "concrete", "below the window's 0.8 m sill"),
            ((2.2125, -0.0125, 1.4125), "concrete", "the stub crossing the window: an opening clears its own wall only"),
            ((2.2125, 0.0125, 1.4125), "air", "the window beside the stub"),
            ((1.0125, 0.5125, 1.0), "plasterboard", "the stud wall's two 12.5 mm boards, one cell"),
            ((0.9875, 0.5125, 1.0), "air", "beside the stud wall"),
            ((1.0125, 0.0125, 1.0), "concrete", "the stud wall inside the solid wall: the solid wall runs through"),
            ((1.0125, 1.4125, 1.0), "air", "the en-suite doorway, cut through the stud wall"),
            ((1.0125, 1.4125, 2.2125), "plasterboard", "above the en-suite door"),
            ((0.4125, 0.5125, -0.1125), "concrete", "the floor slab"),
            ((0.4125, 0.5125, 2.5125), "concrete", "the ceiling slab"),
            ((0.4125, 0.5125, 2.6375), "air", "above the ceiling slab"),
        ])
        # The en-suite leaf, 4 cm, hinged at (0.945, 1.0) on the bedroom's face of the 0.12 m wall: closed
        # it fills the doorway on that face; open it stands square to the wall, 0.8 m into the bedroom.
        shut, wide = ("wood", "air") if doors == "closed" else ("air", "wood")
        expect(c, doors, [((0.9625, 1.4125, 1.0), shut, "the leaf, closed in the doorway"),
                          ((0.5125, 1.0125, 1.0), wide, "the leaf, open, first cell across"),
                          ((0.5125, 1.0375, 1.0), wide, "the leaf, open, second cell across"),
                          ((0.5125, 0.9875, 1.0), "air", "beside the open leaf")])
        across = (sum(c.at(0.8875 + 0.025 * i, 1.4125, 1.0) == "wood" for i in range(10)) if doors == "closed"
                  else sum(c.at(0.5125, 0.9375 + 0.025 * j, 1.0) == "wood" for j in range(8)))
        if not 1 <= across <= 2:
            fails.append(f"{doors}: the 4 cm leaf is {across} cells across, not 1 or 2")
        for (x, y, z), on, what in [((2.0125, 1.0125, 0.3125), True, "the bed's sheet"),
                                    ((2.4375, 1.2375, 0.3375), True, "the bed's corner cell"),
                                    ((2.4625, 1.0125, 0.3125), False, "past the bed's 0.45 m half width"),
                                    ((2.0125, 1.0125, 0.3625), False, "above the sheet")]:
            if c.pec(x, y, z) != on:
                fails.append(f"{doors}: {what} at ({x}, {y}, {z}): pec {not on}")
        src, pos = receiver_cell(g, rec["apartments"][0])
        centre = [o + (i + 0.5) * dx for o, i in zip(g.origin, src)]
        if pos != (0.51, 1.51, 2.2) or max(abs(a - b) for a, b in zip(centre, pos)) > dx / 2 + 1e-9:
            fails.append(f"receiver cell {src} (centre {centre}) does not hold {pos}")
    # A receiver exactly on a cell face belongs to the cell above, in integers: the decided wing's
    # apt-5, y 4600 mm = origin -6900 + 460 x 25 mm.
    face = receiver_cell(SimpleNamespace(origin_mm=(-900, -6900, -700), dx_mm=25), {"receiverMm": [15020, 4600, 2200]})[0]
    if face != (636, 460, 116):
        fails.append(f"a receiver on a cell face (apt-5's y 4600 mm) is in cell {face}, not (636, 460, 116), the one above")
    try:
        whole_mm(0.0255, "the cell")
        fails.append("a 25.5 mm cell was taken as whole millimetres")
    except ValueError:
        pass
        del g, c

    # The record's modelling numbers and leaf geometry are what the grid follows.
    def variant(edit):
        rec, _ = example("closed")
        edit(rec)
        return Cells(build(rec, dx, cpu))

    def leaf(rec):
        return next(o for o in rec["openings"] if o["id"] == "apt-1/door-bath")["leaf"]

    def wall(rec, wid):
        return next(w for w in rec["walls"] if w["id"] == wid)

    base = variant(lambda r: None)
    thin_stub = variant(stub_only)
    for what, start, edit, point, before, after in [
        ("slabs 0.3 m", base, lambda r: r["modelling"].update(slabMm=300), (0.4125, 0.5125, -0.2625), "air", "concrete"),
        ("plasterboard slabs", base, lambda r: r["modelling"].update(slabMaterial="plasterboard"),
         (0.4125, 0.5125, -0.1125), "concrete", "plasterboard"),
        ("a stud wall of 75 mm of boards: 3 cells", base, lambda r: wall(r, "apt-1/w-bed-east").update(materialMm=75),
         (0.9875, 0.5125, 1.0), "air", "plasterboard"),
        ("the two forms swapped: the wall drawn solid runs through, whatever its material", base,
         lambda r: (wall(r, "s-south").update(modelledAs="boards"), wall(r, "apt-1/w-bed-east").update(modelledAs="solid")),
         (1.0125, 0.0125, 1.0), "concrete", "plasterboard"),
        ("a 1 cm stub, no wall under 4 cells", thin_stub, lambda r: stub_only(r)["modelling"].update(minWallWidthCells=4),
         (2.1625, -0.5125, 1.0), "air", "concrete"),
        ("the leaf moved into the solid wall: the wall covers it", base,
         lambda r: leaf(r).update(centreMm=[800, 0], sizeMm=[100, 40], yawMrad=0), (0.8125, 0.0125, 1.0),
         "concrete", "concrete"),
    ]:
        got = (start.at(*point), variant(edit).at(*point))
        if got != (before, after):
            fails.append(f"{what}: {point} was {got[0]}, became {got[1]}; expected {before}, then {after}")
    del base, thin_stub
    sheet = variant(lambda r: r["modelling"].update(bedSheetMm=[300, 400]))
    if not sheet.pec(2.0125, 1.0125, 0.3625):
        fails.append("the bed sheet raised to 0.40 m does not reach 0.3625 m")
    thin = variant(lambda r: leaf(r)["sizeMm"].__setitem__(1, 10))
    n = sum(thin.at(0.8875 + 0.025 * i, 1.4125, 1.0) == "wood" for i in range(10))
    if n != 1:
        fails.append(f"a 1 cm leaf is {n} cells across, not exactly 1 (the nearest layer)")
    for what, edit, words in [
        ("an opening on a missing wall", lambda r: r["openings"][0].update(wallId="nowhere"), "no wall for"),
        ("a wall of a form not drawn", lambda r: wall(r, "s-stub").update(modelledAs="oneCell"), "modelled as 'oneCell'"),
        ("a wall material without coefficients", lambda r: wall(r, "s-stub").update(material="brick"), "brick (s-stub)"),
        ("a leaf material without coefficients", lambda r: leaf(r).update(material="steel"), "steel (apt-1/door-bath)"),
    ]:
        bad, _ = example("closed")
        edit(bad)
        try:
            validate_record(bad)
            fails.append(f"{what} was accepted")
        except ValueError as e:
            if words not in str(e):
                fails.append(f"{what}: refused as {e}, without {words!r}")
    for f in fails:
        print("record path:", f)
    print(f"record path: {'OK' if not fails else 'FAIL'} (walls, openings, leaves, junctions, slabs, bed, receiver; "
          f"each modelling number)")
    return not fails


def stub_only(rec):
    """The example with its stub 1 cm thick and no wall under one cell (the narrowest-wall case's start)."""
    next(w for w in rec["walls"] if w["id"] == "s-stub")["materialMm"] = 10
    rec["modelling"]["minWallWidthCells"] = 1
    return rec


def join(path, key):
    return f"{path}.{key}" if path else key


class Tracked(dict):
    """A record that notes each key read from it by path (walls[].aMm, modelling.slabMm)."""

    def __init__(self, d, path, seen):
        super().__init__({k: track(v, join(path, k), seen) for k, v in d.items()})
        self.path, self.seen = path, seen

    def __getitem__(self, k):
        self.seen.add(join(self.path, k))
        return super().__getitem__(k)

    def get(self, k, default=None):
        self.seen.add(join(self.path, k))
        return super().get(k, default)

    def __contains__(self, k):
        self.seen.add(join(self.path, k))
        return super().__contains__(k)


def track(v, path, seen):
    if isinstance(v, dict):
        return Tracked(v, path, seen)
    if isinstance(v, list):
        return [track(x, path + "[]", seen) for x in v]
    return v


def key_paths(v, path=""):
    """Every key a record holds, by path."""
    if isinstance(v, dict):
        return set().union(set(), *({join(path, k)} | key_paths(x, join(path, k)) for k, x in v.items()))
    if isinstance(v, list):
        return set().union(set(), *(key_paths(x, path + "[]") for x in v))
    return set()


# Read only by validate_record: the format and door state (and the set's name), and the ids that
# order the record and name it in messages. Every other key is read by the grid or the naming.
KEPT_FOR_CHECKS = {"format", "interiorDoors", "openings[].id", "beds[].id"}


def check_record_keys():
    """Both ways: every key of the record is read (by build, geometry, receiver_cell, map_name, or
    validate_record), and nothing is read that the record lacks."""
    dx = 0.025
    fails = []
    for doors in ("closed", "open"):
        rec, _ = example(doors)
        held = key_paths(rec)
        checked, used = set(), set()
        validate_record(track(rec, "", checked))
        r = track(rec, "", used)
        geometry(r, dx)
        g = build(r, dx, torch.device("cpu"))
        for apt in r["apartments"]:
            receiver_cell(g, apt)
            map_name(apt, "h")
        del g
        if held - (checked | used):
            fails.append(f"{doors}: the record holds {sorted(held - (checked | used))}, which the solver never reads")
        if (checked | used) - held:
            fails.append(f"{doors}: the solver reads {sorted((checked | used) - held)}, which the record lacks")
        if held - used != KEPT_FOR_CHECKS or not KEPT_FOR_CHECKS <= checked:
            fails.append(f"{doors}: only the checks read {sorted(held - used)}, expected {sorted(KEPT_FOR_CHECKS)}")
    for f in fails:
        print("record keys:", f)
    print(f"record keys: {'OK' if not fails else 'FAIL'} ({len(held)} keys, all read; {', '.join(sorted(KEPT_FOR_CHECKS))} "
          f"by the checks only)")
    return not fails


def check_no_layout_literals():
    """The grid's layout numbers come from the record: none of the solver's old literals is left."""
    import inspect
    src = "".join(inspect.getsource(f) for f in (geometry, wall_band, in_box, build))
    left = [s for s in ("slab=0.2", "zi(0.30)", "zi(0.35)", "nrm.abs() <= dx)", "else dx / 2", "max(half, dx / 2)",
                        '"concrete"', '"plasterboard"', '"wood"', '"glass"') if s in src]
    print(f"layout literals: {'OK' if not left else 'FAIL'}" + (f" ({', '.join(left)} still in the builder)" if left else ""))
    return not left


def check_rule_numbers():
    """The losses and wavelengths the rules quote are this tool's own (slab_transmission_db at the
    P2040 values; C0 / F0)."""
    _, fps = example("open")
    rules = {r["element"]: r["rule"] for r in fps["materialRules"]}
    fails = []
    for element, name, d in QUOTED_LOSSES:
        quoted = f"{-slab_transmission_db(*material(name), d):.2f} dB"
        print(f"rule numbers: {name} {d * 1000:g} mm at normal incidence: {quoted}")
        if quoted not in rules.get(element, ""):
            fails.append(f"{element!r} does not quote {quoted} for {d * 1000:g} mm of {name}")
    lam = C0 / F0
    if f"{lam:.2f}-{2 * lam:.2f} m" not in rules.get("not modelled: the robot and its dock", ""):
        fails.append(f"the robot's rule does not give one to two wavelengths, {lam:.2f}-{2 * lam:.2f} m")
    for element, words in (("not modelled: the robot and its dock", "OPEN PHYSICS GAP"),
                           ("not modelled: metal furniture and fittings", "unquantified [D]")):
        if words not in rules.get(element, ""):
            fails.append(f"{element!r} does not say {words!r}")
    for f in fails:
        print("rule numbers:", f)
    print(f"rule numbers: {'OK' if not fails else 'FAIL'}")
    return not fails


class FakeClock:
    """A stand-in clock for the gate and watchdog cases: sleep() moves it on."""

    def __init__(self):
        self.t = 0.0

    def now(self):
        return self.t

    def sleep(self, s):
        self.t += s


def check_gpu_gate():
    """Both gates' decisions on canned nvidia-smi lines, with a stand-in clock (no GPU used)."""
    need = 10 * GIB
    fails = []
    for line, ok in [("0, 81000", True), ("5, 81000", True), ("6, 81000", False), ("100, 23000", False),
                     ("0, 14336", True), ("0, 14335", False), ("[N/A], 81000", False), ("", False),
                     ("0, 81000\n0, 81000", False), ("nvidia-smi exit 9: No devices were found", False)]:
        if gpu_idle_ok(line, need)[0] != ok:
            fails.append(f"idle sample {line!r}: expected {'idle' if ok else 'not idle'}")
    # The VRAM gate reads memory.free alone (MiB): 14 GiB = 14336 MiB is enough for 10 GiB + the margin.
    for line, ok in [("81000", True), ("14336", True), ("14335", False), ("[N/A]", False), ("", False),
                     ("97, 81000", False), ("81000\n81000", False), ("nvidia-smi timed out", False)]:
        if gpu_free_ok(line, need)[0] != ok:
            fails.append(f"vram sample {line!r}: expected {'room' if ok else 'no room'}")

    def wait(gate, lines, max_s, log=None):
        clock, it = FakeClock(), iter(lines)
        used, marks = [], []
        sample = lambda: used.append(1) or next(it)
        passed = wait_for_gpu(gate, sample, need, max_s, clock.now, clock.sleep, log, lambda: marks.append(1))
        if len(marks) != len(used):
            fails.append(f"{gate}: {len(marks)} heartbeat marks for {len(used)} samples")
        return passed, clock.t, len(used)

    idle, busy = "1, 81000", "97, 81000"
    said = []
    wait("idle", [busy] * 3 + ["0, 9000"] * 2 + [idle] * 2 + [busy] + [idle] * 25, 600, said.append)
    if [m.split(": ", 1)[1] for m in said] != ["97 % busy", "8.8 GiB free, 14.0 GiB needed", "97 % busy"]:
        fails.append(f"the wait's log said {said}, expected each change of reason once")
    for name, gate, lines, max_s, expect in [
        ("idle", "idle", [idle] * 25, 600, (True, 120.0, 25)),           # samples at 0, 5, ..., 120 s
        ("idle, within a bound of 120 s", "idle", [idle] * 25, 120, (True, 120.0, 25)),
        ("idle: busy at 60 s restarts the window", "idle", [idle] * 12 + [busy] + [idle] * 25, 600, (True, 185.0, 38)),
        ("idle: short of memory throughout", "idle", ["0, 9000"] * 200, 300, (False, 300.0, 61)),
        ("idle: busy throughout", "idle", [busy] * 200, 300, (False, 300.0, 61)),
        ("vram: room at once", "vram", ["20000"], 600, (True, 0.0, 1)),
        ("vram: room after three samples", "vram", ["9000"] * 3 + ["20000"], 600, (True, 15.0, 4)),
        ("vram: no room within 60 s", "vram", ["9000"] * 200, 60, (False, 60.0, 13)),
    ]:
        got = wait(gate, lines, max_s)
        if got != expect:
            fails.append(f"{name}: (passed, at s, samples) {got}, expected {expect}")
    try:
        wait("idle", [idle] * 30, 119)
        fails.append("an idle bound under the window was accepted")
    except ValueError:
        pass
    # The estimate: 89 bytes a cell (Grid 49, finalize() 24, step() 16) plus 2 x 3 x 3 complex64
    # slices; for the wing's 848 x 1412 x 152 cells, about 16 GB.
    shape = (848, 1412, 152)
    est = grid_bytes(shape)
    if est != 848 * 1412 * 152 * 89 + 8 * 3 * 848 * 1412 * 3 * 2:
        fails.append(f"the wing grid's estimate {est / 1e9:.2f} GB is not 89 bytes a cell plus the DFT slices")
    for f in fails:
        print("gpu gate:", f)
    print(f"gpu gate: {'OK' if not fails else 'FAIL'} (vram and idle: samples, window, restart, bound; "
          f"{' x '.join(map(str, shape))} grid {est / 1e9:.1f} GB)")
    return not fails


def check_watchdog():
    """The stall decision on a stand-in clock, and the watchdog thread acting on it."""
    fails = []
    clock = FakeClock()
    hb = Heartbeat(clock.now)
    clock.t = 599.0
    if hb.stalled()[0]:
        fails.append("no steps yet: stalled before 600 s")
    for _ in range(100):  # 1 s steps: the 600 s floor
        clock.t += 1.0
        hb.tick()
    for quiet, want in ((599.0, False), (601.0, True)):
        clock.t = hb.last + quiet
        if hb.stalled()[0] != want or hb.stalled()[2] != 600.0:
            fails.append(f"1 s steps, {quiet} s quiet: {hb.stalled()}")
    hb2 = Heartbeat(clock.now)
    for _ in range(30):  # 10 steps at a time, 80 s each: 20 x 80 s
        clock.t += 800.0
        hb2.tick(10)
    for quiet, want in ((1599.0, False), (1601.0, True)):
        clock.t = hb2.last + quiet
        if hb2.stalled()[:1] != (want,) or hb2.stalled()[2] != 1600.0:
            fails.append(f"80 s steps, {quiet} s quiet: {hb2.stalled()}, expected a 1600 s limit")
    hb2.mark("a gate sample")
    if hb2.stalled()[0] or hb2.count != 0:
        fails.append("a mark is progress")
    # The thread: a stalled heartbeat calls on_stall once.
    hb3 = Heartbeat(clock.now)
    clock.t += 700.0
    called = []
    t = start_watchdog(hb3, lambda quiet, limit: called.append((quiet, limit)), period_s=0.01)
    t.join(5.0)
    if called != [(700.0, 600.0)] or t.is_alive():
        fails.append(f"the watchdog thread called on_stall {called}")
    for f in fails:
        print("watchdog:", f)
    print(f"watchdog: {'OK' if not fails else 'FAIL'} (600 s floor, 20 steps, marks, the thread)")
    return not fails


def check_faults():
    """Xid lines, the retry decision and the retry's command line (nothing is executed)."""
    fails = []
    journal = ("Nov 14 03:12:00 host kernel: usb 1-1: new device\n"
               "Nov 14 03:12:01 host kernel: NVRM: Xid (PCI:0000:3b:00): 109, pid=4242, name=python3, Ch 00000008\n"
               "Nov 14 03:12:02 host kernel: NVRM: GPU at PCI:0000:3b:00: GPU-1234\n")
    if xid_lines(journal) != [journal.splitlines()[1]]:
        fails.append(f"Xid lines {xid_lines(journal)}")
    for retry_of, apt, want in ((None, "apt-3", "retry"), ("apt-3", "apt-3", "stop"), ("apt-2", "apt-3", "retry"),
                                (None, None, "exit"), ("reference", "reference", "stop")):
        if fault_action(retry_of, apt) != want:
            fails.append(f"fault on {apt} in the retry of {retry_of}: {fault_action(retry_of, apt)}, expected {want}")
    argv = ["python", "-I", "tools/radio/fdtd869.py", "--inputs", "r.json", "--retry-of", "apt-1", "--out", "o", "--retry-of=apt-1"]
    if retry_argv(argv, "apt-2") != ["python", "-I", "tools/radio/fdtd869.py", "--inputs", "r.json", "--out", "o", "--retry-of", "apt-2"]:
        fails.append(f"retry command line {retry_argv(argv, 'apt-2')}")
    with tempfile.TemporaryDirectory() as d:
        entries = [{"apartment": "apt-3", "kind": "stall", "xid": []}, {"apartment": "apt-4", "kind": "cuda-error", "xid": ["x"]}]
        with open(os.path.join(d, "xid.log"), "w") as fh:
            fh.write("".join(json.dumps(e) + "\n" for e in entries))
        if faults_of(d, "apt-4") != entries[1:] or faults_of(d, "apt-1") != []:
            fails.append("xid.log is not read back per apartment")
    for f in fails:
        print("faults:", f)
    print(f"faults: {'OK' if not fails else 'FAIL'} (Xid lines, retry once then stop, the retry's command line, xid.log)")
    return not fails


def check_resume():
    """Resume keeps a receiver of the same run whose map has its sha256, and refuses another run's --out."""
    fails = []
    with tempfile.TemporaryDirectory() as d:
        key = {"layoutFingerprint": "ab", "toolSha256": "cd", "commit": "1" * 40, "dxM": 0.025, "periods": 420,
               "sourceAxis": [0.0, 0.0, 1.0], "tag": ""}
        if resumed_receivers(d, key) != {}:
            fails.append("an empty --out resumed something")
        for name, data in (("apt-1.f32", b"one"), ("apt-2.f32", b"two")):
            open(os.path.join(d, name), "wb").write(data)
        good = hashlib.sha256(b"one").hexdigest()
        man = {"radioInputs": {"layoutFingerprint": "ab"}, "toolSha256": "cd", "commit": "1" * 40, "dxM": 0.025,
               "periods": 420, "sourceAxis": [0.0, 0.0, 1.0], "tag": "",
               "receivers": [{"apartment": "apt-1", "file": "apt-1.f32", "sha256": good},
                             {"apartment": "apt-2", "file": "apt-2.f32", "sha256": good},
                             {"apartment": "apt-3", "file": "apt-3.f32", "sha256": good}]}
        write_json(os.path.join(d, "manifest.json"), man)
        if sorted(resumed_receivers(d, key)) != ["apt-1"]:
            fails.append(f"kept {sorted(resumed_receivers(d, key))}, expected apt-1 only (apt-2 changed, apt-3 gone)")
        for k, v in (("layoutFingerprint", "ef"), ("tag", "h"), ("periods", 400), ("sourceAxis", [0.70710678, 0.70710678, 0.0]),
                     ("commit", "2" * 40), ("commit", None)):
            try:
                resumed_receivers(d, dict(key, **{k: v}))
                fails.append(f"another run's --out (other {k}) was resumed")
            except ValueError:
                pass
    for f in fails:
        print("resume:", f)
    print(f"resume: {'OK' if not fails else 'FAIL'}")
    return not fails


def within_estimate(what, pm, est):
    """A measured peak against its estimate (grid_bytes): the estimate must hold."""
    ok = pm.peak <= est
    print(f"memory: {what}: peak {pm.peak / 1e6:.0f} MB, estimate {est / 1e6:.0f} MB{'' if ok else ' -- OVER THE ESTIMATE'}")
    return ok


def check_provenance():
    """The manifest names committed paths only: the command by file names, the record by its
    committed path, its source and every input by a repository path with its sha256; a source
    counts only with the record's bytes; --commit takes a full commit id and nothing else; and
    this tool runs no git."""
    fails = []
    argv = ["tools/radio/fdtd869.py", "--inputs", "code/target-devices/out/radio_inputs.open.json", "--out",
            "/srv/x/out/radio-open", "--device", "cuda", "--source-axis", "0.70710678,0.70710678,0", "--tag", "h"]
    want = "fdtd869.py --inputs radio_inputs.open.json --out radio-open --device cuda --source-axis 0.70710678,0.70710678,0 --tag h"
    if command_line(argv) != want:
        fails.append(f"command {command_line(argv)!r}")
    _, fps = example("open")
    side = sha256(fingerprints_path(os.path.join(EXAMPLE, "inputs-open.json")))
    manifest = {"command": command_line(argv), "radioInputs": radio_inputs_block(fps), "inputs": manifest_inputs(fps, side)}
    if manifest["radioInputs"]["file"] != "docs/devices/radio_channel/radio_inputs.open.json" \
            or manifest["radioInputs"]["sha256"] != fps["layoutFingerprint"] or uncommitted_paths(manifest):
        fails.append(f"a manifest from the example names {manifest['radioInputs']['file']}, "
                     f"uncommitted {uncommitted_paths(manifest)}")
    want_inputs = {"docs/devices/radio_channel/radio_inputs.open.json": fps["layoutFingerprint"],
                   "docs/devices/radio_channel/radio_inputs.open.json.fingerprints.json": side}
    if manifest["inputs"] != want_inputs:
        fails.append(f"the example's inputs {manifest['inputs']}, expected {want_inputs}")
    for what, edit in [("a directory in the command", lambda m: m.update(command="fdtd869.py --inputs out/radio_inputs.open.json")),
                       ("the record anywhere else", lambda m: m["radioInputs"].update(file="radio_inputs.json")),
                       ("an absolute source", lambda m: m["radioInputs"]["source"].update(recording="/tmp/wing.json")),
                       ("a source in a build directory",
                        lambda m: m["radioInputs"]["source"].update(recording="code/target-devices/tmp/wing.json")),
                       ("an input in an output directory", lambda m: m["inputs"].update({"out/radio_inputs.open.json": "0" * 64}))]:
        m = json.loads(json.dumps(manifest))
        edit(m)
        if not uncommitted_paths(m):
            fails.append(f"{what} passed as committed")
    src = fps["source"]
    root = os.path.dirname(os.path.dirname(os.path.dirname(EXAMPLE)))  # tools/radio/example -> the repository
    if source_problem(root, src) is not None:
        fails.append(f"the example's own source: {source_problem(root, src)}")
    for what, s in [("with other bytes", dict(src, sha256="0" * 64)),
                    ("missing", dict(src, recording="tools/radio/example/no-such-wing.json")),
                    ("outside the repository", dict(src, recording="/tmp/wing.json"))]:
        if source_problem(root, s) is None:
            fails.append(f"a source {what} passed")
    sha = "0123456789abcdef0123456789abcdef01234567"  # stamp_vectors.json's cases (N-29 R2)
    if commit_problem(sha) is not None:
        fails.append(f"--commit {sha}: {commit_problem(sha)}")
    for commit, words in (("", "empty"), (sha[:7], "full commit id"), (sha[:39], "full commit id"),
                          (sha + "8", "full commit id"), (sha + "+wip", "full commit id"), (sha + "-dirty", "full commit id"),
                          (sha.upper(), "full commit id"), ("unknown", "full commit id"), (sha + "\n", "full commit id"),
                          ("ab" * 32, "full commit id")):
        if words not in (commit_problem(commit) or ""):
            fails.append(f"--commit {commit!r}: {commit_problem(commit)!r}, not refused as {words!r}")
    # No run-time git (N-29): the commit is given, committed bytes are the tree's test.
    text = open(os.path.abspath(__file__)).read()
    calls = [q + "g" + "it" + q for q in ('"', "'")]  # the program's name as a quoted argument, built so as not to be one
    if any(c in text for c in calls):
        fails.append("this tool still runs git")
    for f in fails:
        print("provenance:", f)
    print(f"provenance: {'OK' if not fails else 'FAIL'} (file names in the command, the committed record path, "
          f"inputs by path and sha256, the source's bytes, a full --commit, no git)")
    return not fails


def check(device, gate, hb=None, quick=False):
    """Validation: the record path, provenance, the GPU gates, the watchdog, faults and resume
    (on the CPU, no GPU used), then (not with quick) the solver on small domains (free-space
    decay and a concrete slab) on `device`, each solve's measured peak memory within its estimate."""
    # The CPU cases measure the resident set: every array of 1 MiB or more mapped and unmapped
    # on its own, so it follows what is allocated (glibc's M_MMAP_THRESHOLD, -3; else it moves).
    ctypes.CDLL(None).mallopt(-3, 1 << 20)
    dx = 0.025
    ok = (check_record_path() & check_record_keys() & check_no_layout_literals() & check_rule_numbers()
          & check_provenance() & check_gpu_gate() & check_watchdog() & check_faults() & check_resume())
    report = {}
    if quick:
        print("check:", "OK (quick: no FDTD solve)" if ok else "FAIL")
        return ok, report
    # 1) Free space: |E| ~ 1/r in the equatorial plane of the dipole, far field (r >= 1 m = 2.9 lambda).
    N = 200
    gate(grid_bytes((N, N, 96), 1, 1))
    with PeakMemory(device) as pm:
        g = Grid((N, N, 96), dx, device)
        g.finalize()
        src = (N // 2, N // 2, 48)
        steps = periods_to_steps(g, 60)
        win = (steps - periods_to_steps(g, 10), steps)
        maps = run_cw(g, src, steps, [win], [48], beat=hb)[win][0]
        del g
    ok &= within_estimate("free-space solve", pm, grid_bytes((N, N, 96), 1, 1))
    radii = [1.0, 1.5, 2.0]
    vals = []
    for r in radii:
        ii = src[0] + int(round(r / dx))
        vals.append(maps[ii, src[1]])
    slope = [10 * math.log10(vals[0] / v) for v in vals]
    expected = [20 * math.log10(r / radii[0]) for r in radii]
    err = max(abs(a - b) for a, b in zip(slope, expected))
    report["freeSpaceDecayErrDb"] = err
    ok &= err < 1.0
    print(f"free space: |E|^2 drop 1->1.5->2 m {['%.2f' % s for s in slope]} dB, 1/r^2 gives {['%.2f' % e for e in expected]} dB, worst {err:.2f} dB")
    # 2) Concrete slab 0.12 m at 1.5 m from the source: received power behind the slab vs the same point without it.
    eps, sig = material("concrete")
    gate(grid_bytes((N, N, 96), 1, 1))
    xs = src[0] + int(round(1.5 / dx))
    with PeakMemory(device) as pm:
        g2 = Grid((N, N, 96), dx, device)
        g2.eps_r[xs:xs + int(round(0.12 / dx)), :, :] = eps
        g2.sigma[xs:xs + int(round(0.12 / dx)), :, :] = sig
        g2.finalize()
        m2 = run_cw(g2, src, steps, [win], [48], beat=hb)[win][0]
        del g2
    ok &= within_estimate("slab solve", pm, grid_bytes((N, N, 96), 1, 1))
    probe = xs + int(round(0.12 / dx)) + int(round(0.6 / dx))
    # Average over a lambda/2 neighbourhood laterally to suppress the edge-diffraction ripple.
    span = int(round(0.17 / dx))
    p_with = m2[probe, src[1] - span:src[1] + span + 1].mean()
    p_free = maps[probe, src[1] - span:src[1] + span + 1].mean()
    fdtd_db = 10 * math.log10(p_with / p_free)
    ana_db = slab_transmission_db(eps, sig, 0.12)
    report["slabFdtdDb"], report["slabAnalyticDb"] = fdtd_db, ana_db
    ok &= abs(fdtd_db - ana_db) < 1.5
    print(f"concrete slab 0.12 m: FDTD {fdtd_db:.2f} dB, plane-wave analytic {ana_db:.2f} dB (eps'={eps:.2f}, sigma={sig:.4f} S/m)")
    print("check:", "OK" if ok else "FAIL")
    return ok, report


def select_device(args, ap):
    """--device as given, never guessed. For cuda, the solve runs on --gpu, the GPU the gate
    samples (nvidia-smi's numbering, so CUDA is told to number by PCI bus as nvidia-smi does)."""
    if args.device == "cpu":
        return torch.device("cpu")
    seen = os.environ.get("CUDA_VISIBLE_DEVICES")
    if seen is not None and seen != args.gpu:
        ap.error(f"CUDA_VISIBLE_DEVICES={seen!r} would put the solve on another GPU than the one gated (--gpu {args.gpu})")
    os.environ["CUDA_DEVICE_ORDER"] = "PCI_BUS_ID"
    os.environ["CUDA_VISIBLE_DEVICES"] = args.gpu
    if not torch.cuda.is_available():
        ap.error(f"--device cuda: GPU {args.gpu} is not available to torch")
    return torch.device("cuda", 0)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--check", action="store_true")
    ap.add_argument("--quick", action="store_true", help="with --check: the record, gate, fault and resume cases only (no FDTD solve)")
    ap.add_argument("--estimate", action="store_true",
                    help="with --inputs: print the record's grid and its memory estimate, solve nothing (no --device needed)")
    ap.add_argument("--commit", help="required for a solve (not with --draft): the commit of main it runs at, a full "
                                     "commit id (no +wip), recorded as the manifest's commit")
    ap.add_argument("--draft", action="store_true",
                    help="a development run: the manifest says draft and records no commit")
    ap.add_argument("--inputs", help="the record (vigil_radio_inputs --out FILE), FILE.fingerprints.json beside it")
    ap.add_argument("--out")
    ap.add_argument("--device", choices=("cpu", "cuda"), help="required: cpu or cuda, never guessed")
    ap.add_argument("--threads", type=int, help="CPU threads (torch.set_num_threads)")
    ap.add_argument("--gpu", default="0", help="with --device cuda: the GPU to gate on and solve on (nvidia-smi index or UUID)")
    ap.add_argument("--gpu-gate", choices=GPU_GATES, default="vram",
                    help="with --device cuda: vram waits for room beside other jobs (default), idle for an unused GPU")
    ap.add_argument("--gpu-wait-max-s", type=float, default=3600.0,
                    help=f"with --device cuda: the longest wait at the gate before each receiver (idle: at least {GPU_WINDOW_S})")
    ap.add_argument("--retry-of", help="set by the solver itself: this process retries that receiver after a fault")
    ap.add_argument("--dx", type=float, default=0.025)
    ap.add_argument("--periods", type=int, default=420)
    ap.add_argument("--only", default="", help="comma-separated apartment ids")
    ap.add_argument("--source-axis", default="0,0,1",
                    help="the receiver dipole's axis, x,y,z (normalised); default vertical")
    ap.add_argument("--tag", default="", help="suffix of the map files, e.g. 'h' writes apt-1.h.f32")
    args = ap.parse_args()
    if args.commit is not None and commit_problem(args.commit):
        ap.error(f"--commit: {commit_problem(args.commit)}")
    if args.estimate:
        if not args.inputs:
            ap.error("--estimate needs --inputs")
        try:
            _, rec, fps = load_inputs(args.inputs)
        except (OSError, ValueError, KeyError) as e:
            ap.error(f"--inputs: {e}")
        shape, _, _ = geometry(rec, args.dx)
        need = grid_bytes(shape)
        print(f"{os.path.basename(args.inputs)}: layout {fps['layoutFingerprint'][:12]}, interior doors {fps['interiorDoors']}: "
              f"grid {shape[0]} x {shape[1]} x {shape[2]} = {shape[0] * shape[1] * shape[2]} cells at {args.dx} m; "
              f"estimated {need / 1e9:.1f} GB ({need / GIB:.1f} GiB) per receiver, "
              f"{(need + GPU_MARGIN_BYTES) / GIB:.1f} GiB free needed at the VRAM gate; {len(rec['apartments'])} receivers; "
              + (f"commit {args.commit}" if args.commit else "no --commit (a solve needs one)"))
        return
    if not args.check and args.draft and args.commit is not None:
        ap.error("--draft records no commit: give --commit for a solve, or --draft, not both")
    if not args.check and not args.draft and args.commit is None:
        ap.error("no commit: --commit SHA is required, the commit of main this solve runs at (or --draft for a development run)")
    if args.device is None:
        ap.error("--device cpu|cuda is required")
    if args.threads:
        torch.set_num_threads(args.threads)
    if args.gpu_wait_max_s <= 0 or (args.gpu_gate == "idle" and args.gpu_wait_max_s < GPU_WINDOW_S):
        ap.error(f"--gpu-wait-max-s must be positive, and with --gpu-gate idle at least the {GPU_WINDOW_S} s window")
    state = SimpleNamespace(apartment=None, started=time.time(), out=None, retry_of=args.retry_of, lock=threading.Lock())
    hb = Heartbeat()
    if args.device == "cuda":
        # Watched from before CUDA starts: a hung GPU can block there too.
        hb.mark("starting CUDA")
        start_watchdog(hb, lambda quiet, limit: on_fault(
            state, "stall", f"no progress for {quiet:.0f} s (limit {limit:.0f} s) in {hb.what}, after {hb.count} steps"))
    device = select_device(args, ap)
    cuda = device.type == "cuda"
    gate = (lambda need: require_gpu(args.gpu_gate, args.gpu, need, args.gpu_wait_max_s, hb.mark)) if cuda else (lambda need: None)
    if args.check:
        hb.mark("the check")
        ok, _ = check(device, gate, hb if cuda else None, quick=args.quick)
        sys.exit(0 if ok else 1)
    if not (args.inputs and args.out):
        ap.error("--inputs and --out are required (or --check)")
    try:
        _, rec, fps = load_inputs(args.inputs)
    except (OSError, ValueError, KeyError) as e:
        ap.error(f"--inputs: {e}")
    apts = rec["apartments"]
    only = set(filter(None, args.only.split(",")))
    if only - {a["id"] for a in apts}:
        ap.error(f"--only: no apartment {sorted(only - {a['id'] for a in apts})} in the record")
    root = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
    a = [float(v) for v in args.source_axis.split(",")]
    norm = math.sqrt(sum(v * v for v in a))
    if len(a) != 3 or norm == 0:
        ap.error("--source-axis needs three numbers, not all zero")
    axis = tuple(v / norm for v in a)
    if not args.draft:
        problem = source_problem(root, fps["source"])
        if problem:
            ap.error(f"--inputs: {problem}; maps for the data patch come from a committed wing file "
                     f"(give --draft for a development run)")
    manifest = {
        "tool": "tools/radio/fdtd869.py",
        # File names only: the manifest names no directory of the machine that ran it.
        "command": command_line(sys.argv),
        # The commit of main as given (no git asked here); a draft has none.
        **({"draft": True} if args.draft else {"commit": args.commit}),
        # The solver's own bytes, as they ran.
        "toolSha256": sha256(os.path.abspath(__file__)),
        "radioInputs": radio_inputs_block(fps),
        # Every input by its path from the repository root and its sha256: the committed tree's test.
        "inputs": manifest_inputs(fps, sha256(fingerprints_path(args.inputs))),
        "frequencyHz": F0,
        "dxM": args.dx,
        "periods": args.periods,
        "heightsM": list(HEIGHTS),
        "materials": {k: {"epsR": material(k)[0], "sigmaSm": material(k)[1], "source": "ITU-R P.2040-4 Table 3"} for k in P2040},
        "materialRules": {r["element"]: r["rule"] for r in fps["materialRules"]},  # the rules' text, from the fingerprints file
        "sourceAxis": list(axis),
        "tag": args.tag,
        "runtime": {
            "python": sys.version.split()[0],
            "torch": torch.__version__,
            "cuda": torch.version.cuda,
            "device": torch.cuda.get_device_name(0) if cuda else "cpu",
            "threads": torch.get_num_threads(),
            "gpuGate": args.gpu_gate if cuda else None,
        },
        "receivers": [],
        # GPU faults (CUDA errors, stalls) of receivers since solved, with the kernel's Xid lines (--out/xid.log).
        "faults": [],
    }
    if not args.draft and uncommitted_paths(manifest):
        ap.error(f"the manifest would name {uncommitted_paths(manifest)}, which are not committed paths")
    os.makedirs(args.out, exist_ok=True)
    state.out = args.out
    try:
        done = resumed_receivers(args.out, run_key(manifest))
    except ValueError as e:
        print(f"fdtd869: {e}", file=sys.stderr)
        sys.exit(2)
    if os.path.exists(os.path.join(args.out, "manifest.json")):
        manifest["faults"] = json.load(open(os.path.join(args.out, "manifest.json"))).get("faults", [])
    copy = os.path.basename(manifest["radioInputs"]["file"])  # the committed copy's file name
    for src_path, name in ((args.inputs, copy), (fingerprints_path(args.inputs), fingerprints_path(copy))):
        dst = os.path.join(args.out, name)
        if not (os.path.exists(dst) and os.path.samefile(src_path, dst)):
            shutil.copyfile(src_path, dst)
    todo = [apt for apt in apts if (not only or apt["id"] in only) and apt["id"] not in done]
    if done:
        print(f"resumed: {', '.join(sorted(done))} already solved for this run", flush=True)
    if not todo:
        print("nothing to solve", flush=True)
        return
    def guarded(name, solve):
        """solve() as `name`'s solve: a CUDA error is a fault (on_fault retries or stops)."""
        state.apartment, state.started = name, time.time()
        hb.mark(name)
        try:
            out = solve()
        except RuntimeError as e:
            if not cuda:
                raise
            kind = "out-of-memory" if isinstance(e, torch.cuda.OutOfMemoryError) else "cuda-error"
            on_fault(state, kind, f"{type(e).__name__}: {e}")
        state.apartment = None
        for f in faults_of(args.out, name):  # a fault this receiver has now come through
            if f not in manifest["faults"]:
                manifest["faults"].append(f)
        return out

    gate(grid_bytes((200, 200, 96), 1, 1))
    r0, e2_ref, pg_ref = guarded("reference", lambda: reference(args.dx, device, axis, hb if cuda else None))
    if cuda:
        torch.cuda.empty_cache()
    manifest["reference"] = {"r0M": r0, "pathGainDb": 10 * math.log10(pg_ref), "note": "PG(x) = PG_ref * (|E(x)|^2 / 3) / |E_ref(r0)|^2: random pendant polarisation, isotropic"}
    shape, _, _ = geometry(rec, args.dx)
    need = grid_bytes(shape)
    print(f"grid {shape[0]} x {shape[1]} x {shape[2]} cells, estimated {need / 1e9:.1f} GB ({need / GIB:.1f} GiB) per receiver", flush=True)
    receivers = dict(done)
    for apt in todo:
        gate(need)
        receivers[apt["id"]] = guarded(apt["id"], lambda: solve_receiver(rec, apt, args, device, axis, pg_ref, e2_ref,
                                                                         hb if cuda else None, need, manifest["runtime"]["device"]))
        if cuda:
            torch.cuda.empty_cache()
        manifest["receivers"] = [receivers[x["id"]] for x in apts if x["id"] in receivers]
        write_json(os.path.join(args.out, "manifest.json"), manifest)


def reference(dx, device, axis, beat):
    """The free-space reference: same dipole, same cell size, |E|^2 at r0 in its equatorial
    plane, along the horizontal direction perpendicular to the axis (+x for the vertical
    dipole). (r0, |E_ref(r0)|^2, PG_ref)."""
    ref = Grid((200, 200, 96), dx, device)
    ref.finalize()
    rsteps = periods_to_steps(ref, 60)
    rwin = (rsteps - periods_to_steps(ref, 10), rsteps)
    rmap = run_cw(ref, (100, 100, 48), rsteps, [rwin], [48], axis, beat)[rwin][0]
    ph = math.hypot(axis[0], axis[1])
    perp = (1.0, 0.0) if ph < 1e-9 else (-axis[1] / ph, axis[0] / ph)
    cells = 2.0 / dx
    di, dj = int(round(perp[0] * cells)), int(round(perp[1] * cells))
    # The reference cell lies on the grid, so off the axes it is not exactly 2 m from the
    # source (2.015 m on the diagonal): normalise at its own distance. 2.0 m for the vertical.
    r0 = dx * math.hypot(di, dj)
    e2_ref = float(rmap[100 + di, 100 + dj])
    lam = C0 / F0
    pg_ref = 1.5 * (lam / (4 * math.pi * r0)) ** 2  # short dipole (G = 1.5) to a matched isotropic antenna
    return r0, e2_ref, pg_ref


def solve_receiver(rec, apt, args, device, axis, pg_ref, e2_ref, beat, need, device_name):
    """One receiver's map, written to --out; its manifest entry."""
    cuda = device.type == "cuda"
    t0 = time.time()
    if cuda:
        torch.cuda.reset_peak_memory_stats()
    g = build(rec, args.dx, device)
    ox, oy, oz = g.origin
    # Receiver: the RCU antenna at the room node's ceiling mount (vigil_hw::room::INSTALL.antenna), from the record.
    src, pos = receiver_cell(g, apt)
    steps = periods_to_steps(g, args.periods)
    w40 = periods_to_steps(g, 40)
    wins = [(steps - 2 * w40, steps - w40), (steps - w40, steps)]
    ks = [int(round((h - oz) / args.dx)) for h in HEIGHTS]
    res = run_cw(g, src, steps, wins, ks, axis, beat)
    late = res[wins[1]]
    early = res[wins[0]]
    pg = [10 * np.log10(np.maximum(pg_ref * (m / 3.0) / e2_ref, 1e-30)) for m in late]
    pg_early = [10 * np.log10(np.maximum(pg_ref * (m / 3.0) / e2_ref, 1e-30)) for m in early]
    # Convergence over the interior (exclude the absorbing layer).
    n = g.npml
    conv = float(np.median(np.abs(pg[1][n:-n, n:-n] - pg_early[1][n:-n, n:-n])))
    arr = np.stack([p.T.astype(np.float32) for p in pg])  # (3, ny, nx)
    path = os.path.join(args.out, map_name(apt, args.tag))
    arr.tofile(path + ".tmp")
    os.replace(path + ".tmp", path)
    entry = {
        "apartment": apt["id"],
        "positionM": list(pos),
        "file": os.path.basename(path),
        "sha256": sha256(path),
        "shape": list(arr.shape),
        "originM": [ox, oy],
        "convergenceMedianDb": conv,
        "seconds": time.time() - t0,
        "device": device_name,
        "estimatedBytes": need,
    }
    peak = ""
    if cuda:
        entry["peakVramBytes"] = torch.cuda.max_memory_allocated()
        over = " -- OVER THE ESTIMATE" if entry["peakVramBytes"] > need else ""
        peak = f", peak {entry['peakVramBytes'] / 1e9:.1f} GB of the estimated {need / 1e9:.1f} GB{over}"
    print(f"{apt['id']}: {arr.shape} in {time.time() - t0:.0f} s, convergence median {conv:.3f} dB{peak}", flush=True)
    del g
    return entry


if __name__ == "__main__":
    main()
