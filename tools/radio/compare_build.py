#!/usr/bin/env python3
"""The radio grid built from the record against the grid built from the layout it replaces.

Up to commit dc5786b, tools/radio/fdtd869.py built its grid from the wing recording's
layout (--layout, metres as the recording holds them, materials decided in the solver).
Now it builds it from the record vigil_radio_inputs writes (--inputs: whole millimetres,
materials and door leaves decided in vigil_ecall::radio_inputs). This tool builds both
grids on the CPU for one wing and counts the cells that differ in each array (eps_r,
sigma, pec), by cause:

- rounding: the old builder on the layout against the old builder on the same layout
  with every value the record carries put back from the record (whole mm and mrad, the
  layout's own order). The inputs move by under half a millimetre, so a cell can flip
  only where it lies on the edge of an element; every such cell's distance to the
  nearest edge of the layout's elements is measured, and must be within that movement.
- composition: the old builder on the rounded layout against the new builder on the
  record, in five kinds:
  - reclassified by construction: the old builder chose a wall's material by its id
    (classify_wall: an apartment's w-bath-*, w-bed-*, w-living-* and notch walls were
    plasterboard); the record takes it from the layout's construction (Wall.construction),
    so a wall the two classify differently is redrawn in its band (the old band or the
    new) and where it meets other walls. The walls are listed;
  - wall width, per wall class: the old builder drew a wall where |n| <= t/2 on cell
    centres, so a 0.12 m wall was 4 or 5 cells by how it sat on the grid, and a one-cell
    partition on a cell face 1 or 2 by float32 rounding; the new one draws a fixed
    max(1, round(t / dx)) cells centred on the wall line;
  - where walls meet: the old builder painted walls in the layout's order, each over the
    last, so where walls overlap the material depended on that order; the record has no
    order and the new builder's rule does not need one (concrete over plasterboard, an
    opening clears only its own wall). Each such cell must lie where two or more walls
    overlap;
  - the old leaves: the old builder closed every entrance and corridor door with a wood
    leaf of its own; the new one follows the layout, where those doors have no leaf (air);
  - the layout's leaves (door v2), which the old builder did not know.
  Wood comes only from leaves in both builders, so a change to or from wood is a leaf's;
  any other change outside a wall overlap is a bug.

It also checks that the record's material, form and material thickness for every wall
are what the layout's construction gives (a solid Concrete layer; Plasterboard boards,
layers x board thickness), that its modelling numbers are what the old builder used
(slabs 0.2 m concrete, the bed sheet at 0.30-0.35 m, no wall under a cell), that the
record has a leaf exactly where the layout does, and that every receiver lands in the
same source cell, unless rounding to whole millimetres carried it across a cell face
(receiver_flip). The grids are the solver's full size (848 x 1412 x 152 cells for the
decided wing): about 16 GB of memory per build, three builds.

  python3 tools/radio/compare_build.py --layout code/target-devices/tmp/wing_night-e0d0911.json \\
      --inputs code/target-devices/rin/work/e0d0911-open.json --old OLD.py --dx 0.025 --threads 4 --json report.json
  python3 tools/radio/compare_build.py --check --old OLD.py     the comparison on the solver's example wing

--old is the old fdtd869.py, the file of commit dc5786b (tools/radio/fdtd869.py there), and is
required, --check included: this tool runs no git.
Exit 0 when every difference is explained, 1 otherwise.
"""
import argparse
import gc
import gzip
import hashlib
import importlib.util
import json
import math
import os
import sys
from types import SimpleNamespace

import numpy as np
import torch

HERE = os.path.dirname(os.path.abspath(__file__))
OLD_COMMIT = "dc5786b"  # the last commit whose fdtd869.py built the grid from the layout
CPU = torch.device("cpu")


def load_module(name, path):
    # No __pycache__ beside a reference file (the old builder may sit in a read-only export).
    sys.dont_write_bytecode = True
    spec = importlib.util.spec_from_file_location(name, path)
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


def old_builder(path):
    """The old fdtd869.py (OLD_COMMIT's), from the file at `path`; never from git."""
    if not os.path.isfile(path):
        raise SystemExit(f"--old {path}: no such file (the old fdtd869.py, {OLD_COMMIT}:tools/radio/fdtd869.py)")
    return load_module("fdtd869_old", path)


def read_json(path):
    raw = open(path, "rb").read()
    return raw, json.loads(gzip.decompress(raw) if raw[:2] == b"\x1f\x8b" else raw)


def old_leaf(o):
    """The old builder's door rule (its build(), inline): entry and corridor doors closed, the rest open."""
    entry = o["kind"] == "Door" and (not o["id"].startswith("apt-") or o["id"].endswith("door-entry"))
    return "closed" if entry else "open"


# The old builder's own numbers (its build(): slab=0.2 concrete, zi(0.30)-zi(0.35), max(half, dx / 2)),
# as the record states them.
OLD_MODELLING = {"slabMm": 200, "slabMaterial": "concrete", "bedSheetMm": [300, 350], "minWallWidthCells": 1}

# The layout's construction (Wall.construction) as the record states a wall: its P2040 material's
# record material and form.
CONSTRUCTION = {"Concrete": ("concrete", "solid"), "Plasterboard": ("plasterboard", "boards")}


def construction_says(w):
    """The record's (material, modelledAs, materialMm) for a layout wall, from its construction
    alone (layers x layer thickness, whole mm half up), or None if it states none."""
    c = w.get("construction")
    if c is None or c["material"] not in CONSTRUCTION:
        return None
    return CONSTRUCTION[c["material"]] + (math.floor(c["layers"] * c["layerThicknessM"] * 1000 + 0.5),)


def reclassified(old, rec):
    """The walls the old builder's id rule (classify_wall) gives another material than the record."""
    return sorted(w["id"] for w in rec["walls"] if old.classify_wall(w["id"]) != w["material"])


def rules_disagree(old, layout, rec):
    """Where the record's walls are not what the layout's constructions say, its modelling
    numbers not the old builder's, or its leaves not the layout's."""
    out = [] if rec["modelling"] == OLD_MODELLING else [f"modelling {rec['modelling']}, the old builder's {OLD_MODELLING}"]
    walls = {w["id"]: w for w in rec["walls"]}
    for w in layout["walls"]:
        r = walls[w["id"]]
        have, want = (r["material"], r["modelledAs"], r["materialMm"]), construction_says(w)
        if have != want:
            out.append(f"{w['id']}: record {have}, the layout's construction {w.get('construction')} gives {want}")
    ops = {o["id"]: o for o in rec["openings"]}
    for o in layout["openings"]:
        if ("leaf" in ops[o["id"]]) != (o.get("leaf") is not None) or ops[o["id"]]["wallId"] != o["wallId"]:
            out.append(f"{o['id']}: a leaf in the record {'leaf' in ops[o['id']]}, in the layout {o.get('leaf') is not None}")
    return out


def rounded_layout(old, layout, rec):
    """The layout in its own order with every value the record carries taken from the record,
    and the largest distance an element's edge moves by it (m)."""
    lay = json.loads(json.dumps(layout))
    walls = {w["id"]: w for w in rec["walls"]}
    ops = {o["id"]: o for o in rec["openings"]}
    beds = {b["id"]: b for b in rec["beds"]}
    lay_beds = [f for f in lay["furniture"] if f["kind"] == "Bed"]
    for kind, have, want in (("walls", {w["id"] for w in lay["walls"]}, set(walls)),
                             ("openings", {o["id"] for o in lay["openings"]}, set(ops)),
                             ("beds", {f["id"] for f in lay_beds}, set(beds))):
        if have != want:
            raise ValueError(f"the record's {kind} are not the layout's: {sorted(have ^ want)}")
    moved = [abs(lay["ceilingHeightM"] - rec["ceilingMm"] / 1000)]
    lay["ceilingHeightM"] = rec["ceilingMm"] / 1000
    for w in lay["walls"]:
        r = walls[w["id"]]
        a, b = [v / 1000 for v in r["aMm"]], [v / 1000 for v in r["bMm"]]
        moved += [math.dist(w["a"], a), math.dist(w["b"], b)]
        w["a"], w["b"] = a, b
        # The old builder reads a thickness only for its concrete walls; the record's is that
        # thickness only for a solid wall (a stud wall's is its boards').
        if old.classify_wall(w["id"]) == "concrete" and r["modelledAs"] == "solid":
            moved.append(abs(w["thicknessM"] - r["materialMm"] / 1000) / 2)
            w["thicknessM"] = r["materialMm"] / 1000
    for o in lay["openings"]:
        r = ops[o["id"]]
        new = {"offsetM": r["offsetMm"] / 1000, "widthM": r["widthMm"] / 1000, "sillM": r["sillMm"] / 1000, "heightM": r["heightMm"] / 1000}
        moved += [abs(o["offsetM"] - new["offsetM"]), abs(o["offsetM"] + o["widthM"] - new["offsetM"] - new["widthM"]),
                  abs(o["sillM"] - new["sillM"]), abs(o["sillM"] + o["heightM"] - new["sillM"] - new["heightM"])]
        o.update(new)
    for f in lay_beds:
        r = beds[f["id"]]
        centre, size, yaw = [v / 1000 for v in r["centreMm"]], [v / 1000 for v in r["sizeMm"]], r["yawMrad"] / 1000
        half_diag = math.hypot(f["sizeM"][0], f["sizeM"][1]) / 2
        moved.append(math.dist(f["position"], centre) + abs(f["yawRad"] - yaw) * half_diag
                     + max(abs(f["sizeM"][0] - size[0]), abs(f["sizeM"][1] - size[1])) / 2)
        f["position"], f["yawRad"] = centre, yaw
        f["sizeM"] = size + list(f["sizeM"][2:])
    return lay, max(moved)


def arrays(g):
    """The material arrays of a built grid (the rest of it is freed)."""
    out = (g.eps_r.clone(), g.sigma.clone(), g.pec.clone(), tuple(g.origin), (g.nx, g.ny, g.nz))
    del g
    gc.collect()
    return out


def centres(origin, dx, cols):
    """Plan cell centres (float64) of columns (N, 2) of indices."""
    return np.stack([origin[0] + (cols[:, 0] + 0.5) * dx, origin[1] + (cols[:, 1] + 0.5) * dx], axis=1)


def edge_distance(old, layout, dx, pts, tol=1e-3):
    """For plan points (N, 2), metres: the distance to the nearest edge the old builder
    decides a cell on (a wall band's sides and ends, an opening's ends, a closed leaf's
    sides, a bed's sides), from the layout's values in float64; and that edge,
    "<element id> <edge>"."""
    x, y = pts[:, 0], pts[:, 1]
    best = np.full(len(x), np.inf)
    label = np.full(len(x), "", dtype=object)

    def take(where, d, what):
        nonlocal best
        closer = where & (d < best)
        best = np.where(closer, d, best)
        label[closer] = what

    on = {}
    for o in layout["openings"]:
        on.setdefault(o["wallId"], []).append(o)
    for w in layout["walls"]:
        (ax, ay), (bx, by) = w["a"], w["b"]
        L = math.hypot(bx - ax, by - ay)
        ux, uy = (bx - ax) / L, (by - ay) / L
        t = (x - ax) * ux + (y - ay) * uy
        n = np.abs(-(x - ax) * uy + (y - ay) * ux)
        half = max(w["thicknessM"] / 2 if old.classify_wall(w["id"]) == "concrete" else dx / 2, dx / 2)
        along = (t >= -tol) & (t <= L + tol)
        across = n <= half + tol
        take(along, np.abs(n - half), f"{w['id']} side")
        take(across, np.minimum(np.abs(t), np.abs(t - L)), f"{w['id']} end")
        for o in on.get(w["id"], []):
            a0, a1 = o["offsetM"], o["offsetM"] + o["widthM"]
            take(across, np.minimum(np.abs(t - a0), np.abs(t - a1)), f"{o['id']} end")
            if old_leaf(o) == "closed":
                take(across & (t >= a0 - tol) & (t <= a1 + tol), np.abs(n - dx), f"{o['id']} leaf side")
    for f in layout["furniture"]:
        if f["kind"] != "Bed":
            continue
        (cx, cy), (sx, sy), yaw = f["position"], f["sizeM"][:2], f["yawRad"]
        c, s = math.cos(yaw), math.sin(yaw)
        lx = np.abs((x - cx) * c + (y - cy) * s)
        ly = np.abs(-(x - cx) * s + (y - cy) * c)
        take(ly <= sy / 2 + tol, np.abs(lx - sx / 2), f"{f['id']} side")
        take(lx <= sx / 2 + tol, np.abs(ly - sy / 2), f"{f['id']} side")
    return best, label


def receiver_flip(p_old, p_new, cell_old, cell_new, origin, dx, tol=1e-9):
    """Whether two source cells differ only because rounding to whole millimetres carried the
    receiver across a cell face: by one cell on each axis they differ on, the face between them
    lying between the old position and the record's. The face's distance from the old position
    (m, the largest over those axes), or None when that is not the cause."""
    worst = 0.0
    for p, q, a, b, o in zip(p_old, p_new, cell_old, cell_new, origin):
        if a == b:
            continue
        face = o + max(a, b) * dx
        if abs(a - b) != 1 or not min(p, q) - tol <= face <= max(p, q) + tol:
            return None
        worst = max(worst, abs(p - face))
    return worst


def material_names(new):
    names = {(1.0, 0.0): "air"}
    for m in new.P2040:
        e, s = new.material(m)
        names[(float(np.float32(e)), float(np.float32(s)))] = m
    return lambda e, s: names.get((float(e), float(s)), f"{float(e):.3f}/{float(s):.4f}")


def compare(old, new, layout, apartments, rec, dx, log=print):
    """The decomposition (module docstring) as a report dict; report["ok"] says whether
    every difference is explained."""
    moved_walls = reclassified(old, rec)
    report = {"dxM": dx, "rules": {"walls": len(rec["walls"]), "openings": len(rec["openings"]),
                                   "disagreements": rules_disagree(old, layout, rec), "reclassified": moved_walls}}
    rlay, moved = rounded_layout(old, layout, rec)
    report["maxInputChangeMm"] = moved * 1000
    log(f"building the old grid on the layout ({dx} m cells, CPU)")
    A = arrays(old.build(layout, dx, CPU))
    log("building the old grid on the layout rounded to the record")
    B = arrays(old.build(rlay, dx, CPU))
    log("building the new grid on the record")
    C = arrays(new.build(rec, dx, CPU))
    report["shape"], report["originM"] = list(C[4]), list(C[3])
    ok = not report["rules"]["disagreements"]
    # One lattice: the same shape, and origins within a nanometre (the new one is whole millimetres
    # exactly, the old one the same sum in floats, which may differ by an ulp).
    if not (A[4] == B[4] == C[4] and all(abs(a - c) <= 1e-9 for o in (A[3], B[3]) for a, c in zip(o, C[3]))):
        report["gridMismatch"] = {"old": [A[4], A[3]], "rounded": [B[4], B[3]], "new": [C[4], C[3]]}
        report["ok"] = False
        return report
    shape, origin = C[4], C[3]
    _, origin_mm, dx_mm = new.geometry_mm(rec, dx)
    # Receivers: the old main()'s source cell (apartment_to_world(apt, (4.38, 0.12)), z 2.2, on its own
    # grid) and the new one (receiver_cell: whole millimetres). Two that differ are explained only by
    # rounding carrying the receiver across a cell face (receiver_flip).
    recs = []
    by_id = {a["id"]: a for a in rec["apartments"]}
    for apt in apartments:
        rx = old.apartment_to_world(apt, (4.38, 0.12))
        oo = A[3]
        cell_old = (int((rx[0] - oo[0]) / dx), int((rx[1] - oo[1]) / dx), int((2.2 - oo[2]) / dx))
        cell_new, pos = new.receiver_cell(SimpleNamespace(origin_mm=origin_mm, dx_mm=dx_mm), by_id[apt["id"]])
        entry = {"apartment": apt["id"], "oldCell": list(cell_old), "newCell": list(cell_new),
                 "positionDeltaMm": 1000 * math.dist((rx[0], rx[1], 2.2), pos)}
        if tuple(cell_old) != tuple(cell_new):
            d = receiver_flip((rx[0], rx[1], 2.2), pos, cell_old, cell_new, origin, dx)
            entry["cellFaceMm"] = None if d is None else d * 1000  # from the old position to the face crossed
            ok &= d is not None
        recs.append(entry)
    report["receivers"] = recs
    name = material_names(new)
    cells = {}
    for k, key in enumerate(("eps_r", "sigma", "pec")):
        cells[key] = {"total": int((A[k] != C[k]).sum()), "rounding": int((A[k] != B[k]).sum()),
                      "composition": int((B[k] != C[k]).sum()), "both": int(((A[k] != B[k]) & (B[k] != C[k])).sum())}
    report["cells"] = cells
    report["cellsInGrid"] = int(np.prod(shape))
    # Rounding: each flipped cell's distance to the nearest edge of the layout's elements.
    flip = (A[0] != B[0]) | (A[1] != B[1]) | (A[2] != B[2])
    cols = torch.unique(flip.nonzero()[:, :2], dim=0).numpy()
    dist, edge = edge_distance(old, layout, dx, centres(origin, dx, cols)) if len(cols) else (np.zeros(0), [])
    bound = moved + 1e-5  # the inputs' movement, plus float32 position noise on a 20 m grid
    per_edge = {}
    for e in edge:
        per_edge[e] = per_edge.get(e, 0) + 1
    report["rounding"] = {"columns": int(len(cols)), "maxEdgeDistanceMm": float(dist.max() * 1000) if len(cols) else 0.0,
                          "boundMm": bound * 1000, "beyondBound": int((dist > bound).sum()),
                          "columnsByNearestEdge": dict(sorted(per_edge.items(), key=lambda kv: (-kv[1], kv[0])))}
    ok &= report["rounding"]["beyondBound"] == 0
    # Composition: a change to or from wood is a leaf's (both builders make wood only for leaves);
    # any other change must lie where two or more walls overlap.
    # The new bands (fixed cell counts, float64) and the old builder's (|nrm| <= max(t/2, dx/2) on
    # float32 centres, the rounded layout's values: what B was built from).
    centres64 = [origin[a] + (torch.arange(shape[a], dtype=torch.float64) + 0.5) * dx for a in (0, 1)]
    X64, Y64 = torch.meshgrid(*centres64, indexing="ij")
    X32, Y32 = torch.meshgrid(*[origin[a] + (torch.arange(shape[a], dtype=torch.float32) + 0.5) * dx for a in (0, 1)],
                              indexing="ij")
    old_walls = {w["id"]: w for w in rlay["walls"]}
    cover = torch.zeros(shape[:2], dtype=torch.int16)
    redrawn = torch.zeros(shape[:2], dtype=torch.bool)  # the old or new band of a reclassified wall
    bands, widths = [], []
    for w in rec["walls"]:
        inside = new.wall_band(w, X64, Y64, dx, rec["modelling"])[0]
        cover += inside.to(torch.int16)
        bands.append((w["id"].split("/", 1)[-1], inside))
        ow = old_walls[w["id"]]
        (ax, ay), (bx, by) = ow["a"], ow["b"]
        L = math.hypot(bx - ax, by - ay)
        ux, uy = (bx - ax) / L, (by - ay) / L
        t = (X32 - ax) * ux + (Y32 - ay) * uy
        n = -(X32 - ax) * uy + (Y32 - ay) * ux
        half = (ow["thicknessM"] / 2) if old.classify_wall(w["id"]) == "concrete" else dx / 2
        old_band = (t >= 0) & (t <= L) & (n.abs() <= max(half, dx / 2))
        if w["id"] in moved_walls:
            redrawn |= inside | old_band
        widths.append((w["material"], inside ^ old_band))
    diff = ((B[0] != C[0]) | (B[1] != C[1])).nonzero()
    groups = {}
    kinds = {"reclassified by construction": 0, "wall width (concrete)": 0, "wall width (plasterboard)": 0,
             "walls meet": 0, "the old leaves": 0, "the layout's leaves": 0}
    unexplained = {}
    walls_at = {}
    width_at = {}
    for i, j, k in diff.tolist():
        if (i, j) not in walls_at:
            walls_at[(i, j)] = " + ".join(sorted(nm for nm, ins in bands if ins[i, j])) or "no wall"
            width_at[(i, j)] = next((m for m, xor in widths if xor[i, j]), None)
        was, now = name(B[0][i, j, k], B[1][i, j, k]), name(C[0][i, j, k], C[1][i, j, k])
        if was == "wood":
            kind = "the old leaves"
        elif now == "wood":
            kind = "the layout's leaves"
        elif redrawn[i, j]:
            kind = "reclassified by construction"
        elif width_at[(i, j)] is not None:
            kind = f"wall width ({width_at[(i, j)]})"
        else:
            kind = "walls meet"
        kinds[kind] = kinds.get(kind, 0) + 1
        if kind == "walls meet" and cover[i, j] < 2:
            unexplained[(i, j)] = unexplained.get((i, j), 0) + 1
        key = (kind, walls_at[(i, j)], was, now)
        groups[key] = groups.get(key, 0) + 1
    report["composition"] = {
        "columns": len(walls_at), "kinds": kinds,
        "unexplained": [{"cell": [int(i), int(j)], "cells": n, "walls": walls_at[(i, j)]} for (i, j), n in list(unexplained.items())[:20]],
        "unexplainedColumns": len(unexplained),
        "groups": [{"kind": kd, "walls": w, "old": a, "new": b, "cells": n}
                   for (kd, w, a, b), n in sorted(groups.items(), key=lambda kv: -kv[1])],
    }
    ok &= not unexplained and cells["pec"]["composition"] == 0
    report["ok"] = bool(ok)
    return report


def summary(r):
    lines = []
    if "gridMismatch" in r:
        return f"the grids differ in shape or origin: {r['gridMismatch']}"
    lines.append(f"grid {' x '.join(map(str, r['shape']))} = {r['cellsInGrid']} cells, origin {r['originM']}")
    lines.append(f"rules: {r['rules']['walls']} walls, {r['rules']['openings']} openings, "
                 f"{len(r['rules']['disagreements'])} disagreements with the layout's constructions")
    for d in r["rules"]["disagreements"]:
        lines.append(f"  {d}")
    by_name = {}
    for wid in r["rules"]["reclassified"]:
        apt, _, rest = wid.partition("/")
        by_name.setdefault(rest or wid, []).append(apt if rest else "")
    lines.append(f"reclassified by construction: {len(r['rules']['reclassified'])} walls the old id rule classed otherwise"
                 + "".join(f"; {name}" + (f" ({', '.join(a for a in apts if a)})" if any(apts) else "")
                           for name, apts in sorted(by_name.items())))
    lines.append(f"inputs move by at most {r['maxInputChangeMm']:.4f} mm from the layout to the record")
    lines.append("differing cells    total   rounding  composition  (both)")
    for k, v in r["cells"].items():
        lines.append(f"  {k:8s} {v['total']:11d} {v['rounding']:10d} {v['composition']:12d} {v['both']:8d}")
    ro = r["rounding"]
    lines.append(f"rounding: {ro['columns']} columns, every one within {ro['maxEdgeDistanceMm']:.4f} mm of an element's edge "
                 f"(bound {ro['boundMm']:.4f} mm; beyond it: {ro['beyondBound']})")
    kinds = {}
    for e, n in ro["columnsByNearestEdge"].items():
        apt, _, rest = e.partition("/")
        k = kinds.setdefault(rest if rest else e, [0, []])
        k[0] += n
        if rest:
            k[1].append(apt)
    for k, (n, apts) in sorted(kinds.items(), key=lambda kv: -kv[1][0]):
        lines.append(f"  {n:7d} columns at {k}" + (f" ({', '.join(sorted(apts))})" if apts else ""))
    co = r["composition"]
    lines.append(f"composition: {co['columns']} columns; " + ", ".join(f"{k} {n}" for k, n in co["kinds"].items())
                 + f" cells; {co['unexplainedColumns']} columns unexplained")
    for g in co["groups"]:
        lines.append(f"  {g['cells']:7d} cells  {g['kind']}: {g['walls']}: {g['old']} -> {g['new']}")
    flips = [x for x in r["receivers"] if x["oldCell"] != x["newCell"]]
    if not flips:
        cells_said = "all the same"
    elif all(x.get("cellFaceMm") is not None for x in flips):
        cells_said = (f"the same but {', '.join(x['apartment'] for x in flips)}'s, which rounding carried across a cell "
                      f"face ({max(x['cellFaceMm'] for x in flips):.4f} mm from it)")
    else:
        cells_said = "DIFFER: " + ", ".join(x["apartment"] for x in flips if x.get("cellFaceMm") is None)
    lines.append(f"receivers: {len(r['receivers'])}, source cells {cells_said}, "
                 f"positions within {max(x['positionDeltaMm'] for x in r['receivers']):.4f} mm")
    lines.append("compare: " + ("OK, every difference explained" if r["ok"] else "FAIL"))
    return "\n".join(lines)


def matches(kinds, want):
    """The exact counts of `want`, and the 0.12 m walls on cell faces now 5 cells (one more row of concrete)."""
    return all(kinds.get(k) == n for k, n in want.items()) and kinds.get("wall width (concrete)", 0) > 0


def kinds_of(r):
    """A report's composition kinds, or why there are none (the grids differ in shape or origin)."""
    return r["composition"]["kinds"] if "composition" in r else {"gridMismatch": r.get("gridMismatch")}


def example(new, doors="open"):
    """The solver's example wing (tools/radio/example, written by vigil_radio_inputs --example):
    its layout and apartments as a recording holds them, and its record for a door state."""
    _, wing = read_json(os.path.join(HERE, "example", "wing.json"))
    _, rec, _ = new.load_inputs(os.path.join(HERE, "example", f"inputs-{doors}.json"))
    return wing["layout"], wing["apartments"], rec


def self_test(old_path):
    dx = 0.025
    fails = []
    # The example's composition cells (its values are whole millimetres, so nothing rounds), each a
    # count of columns x rows x levels:
    #   where walls meet: the en-suite partition's one column inside s-south's band, 2 rows, floor to
    #   ceiling (96 levels): the old builder, painting the partition after the wall, left plasterboard;
    #   the old leaves: door-main's old wood leaf, 24 columns x 2 rows x 82 levels (to 2.05 m), now air;
    #   the layout's leaves: the en-suite leaf open, 0.8 m into the bedroom: 32 x 2 x 82.
    #   reclassified by construction: none (the example's constructions are the old id rule's).
    want = {"walls meet": 1 * 2 * 96, "the old leaves": 24 * 2 * 82, "the layout's leaves": 32 * 2 * 82,
            "reclassified by construction": 0}
    old = old_builder(old_path)
    new = load_module("fdtd869_new", os.path.join(HERE, "fdtd869.py"))
    quiet = lambda m: None
    # 1) The layout's own order.
    layout, apts, rec = example(new)
    r = compare(old, new, layout, apts, rec, dx, quiet)
    if not r["ok"] or not matches(kinds_of(r), want) or any(v["rounding"] for v in r["cells"].values()):
        fails.append(f"case 1: ok {r['ok']}, {kinds_of(r)} (expected {want}), rounding "
                     f"{[v['rounding'] for v in r.get('cells', {}).values()]}")
    meet = [(g["walls"], g["old"], g["new"]) for g in r.get("composition", {}).get("groups", []) if g["kind"] == "walls meet"]
    if meet != [("s-south + w-bed-east", "plasterboard", "concrete")]:
        fails.append(f"case 1: where walls meet {meet}")
    # 2) The partition listed first: the old order gave concrete there too; only the leaves differ.
    layout, apts, rec = example(new)
    layout["walls"].sort(key=lambda w: w["id"] != "apt-1/w-bed-east")
    r = compare(old, new, layout, apts, rec, dx, quiet)
    if not r["ok"] or not matches(kinds_of(r), dict(want, **{"walls meet": 0})):
        fails.append(f"case 2: ok {r['ok']}, {kinds_of(r)}")
    # 3) 0.4 mm on a partition on a cell face: whatever flips is rounding, at the partition's edge.
    layout, apts, rec = example(new)
    for w in layout["walls"]:
        if w["id"] == "apt-1/w-living-north":
            w["a"][1] += 0.0004
            w["b"][1] += 0.0004
    r = compare(old, new, layout, apts, rec, dx, quiet)
    if not r["ok"] or abs(r["maxInputChangeMm"] - 0.4) > 1e-6 or r["rounding"]["beyondBound"]:
        fails.append(f"case 3: ok {r['ok']}, moved {r['maxInputChangeMm']} mm, rounding {r['rounding']}")
    # 4) A record that is not the layout's: a wall the layout builds solid marked as boards.
    layout, apts, rec = example(new)
    s_south = next(w for w in rec["walls"] if w["id"] == "s-south")
    s_south["material"], s_south["modelledAs"], s_south["materialMm"] = "plasterboard", "boards", 25
    r = compare(old, new, layout, apts, rec, dx, quiet)
    if r["ok"] or not r["rules"]["disagreements"]:
        fails.append("case 4: a material the layout's construction did not give was accepted")
    # 6) Reclassified by construction: the second stud wall built solid in the layout (and so in
    #    the record, as vigil_radio_inputs writes it). The old id rule keeps it plasterboard, one
    #    cell; now it is 5 cells of concrete: 52 columns (1.5-2.8 m) x 5 rows x 96 levels.
    layout, apts, rec = example(new)
    lw = next(w for w in layout["walls"] if w["id"] == "apt-1/w-living-north")
    lw["construction"] = {"material": "Concrete", "layers": 1, "layerThicknessM": 0.12}
    next(w for w in rec["walls"] if w["id"] == "apt-1/w-living-north").update(material="concrete", modelledAs="solid",
                                                                              materialMm=120)
    r = compare(old, new, layout, apts, rec, dx, quiet)
    if not r["ok"] or r["rules"]["reclassified"] != ["apt-1/w-living-north"] \
            or not matches(kinds_of(r), dict(want, **{"reclassified by construction": 52 * 5 * 96})):
        fails.append(f"case 6: ok {r['ok']}, reclassified {r['rules']['reclassified']}, {kinds_of(r)}")
    # 5) The edge distance itself: points 0.3 mm inside the concrete band's side and 2 mm past the door's end.
    layout, _, _ = example(new)
    d, e = edge_distance(old, layout, dx, np.array([[0.4, 0.0597], [0.702, 0.0]]))
    if not (abs(d[0] - 0.0003) < 1e-9 and abs(d[1] - 0.002) < 1e-9) or list(e) != ["s-south side", "door-main end"]:
        fails.append(f"case 5: edges {list(e)} at {d}, expected s-south side at 0.0003 and door-main end at 0.002")
    # 7) A receiver flipped by rounding across a cell face is explained; one cell off without the face
    #    between the two positions, or two cells off, is not. (Origin 0, 2.5 cm cells: the face at x 0.025.)
    o3 = (0.0, 0.0, 0.0)
    flip = receiver_flip((0.0249998, 0.51, 2.2), (0.025, 0.51, 2.2), (0, 20, 88), (1, 20, 88), o3, dx)
    if flip is None or abs(flip - 2e-7) > 1e-12:
        fails.append(f"case 7: a receiver 0.0002 mm below a cell face, rounded onto it: {flip}")
    for p_old, p_new, c_old, c_new in [((0.020, 0.51, 2.2), (0.021, 0.51, 2.2), (0, 20, 88), (1, 20, 88)),
                                       ((0.0249998, 0.51, 2.2), (0.025, 0.51, 2.2), (0, 20, 88), (2, 20, 88))]:
        if receiver_flip(p_old, p_new, c_old, c_new, o3, dx) is not None:
            fails.append(f"case 7: cells {c_old} and {c_new} for {p_old} and {p_new} passed as a rounding flip")
    for f in fails:
        print("compare_build check:", f)
    print("check:", "OK" if not fails else "FAIL")
    return not fails


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--check", action="store_true")
    ap.add_argument("--layout", help="the wing recording the old builder read (plain or gzip JSON)")
    ap.add_argument("--inputs", help="the record of the same wing, interior doors open (vigil_radio_inputs --out)")
    ap.add_argument("--old", required=True, help=f"the old fdtd869.py, the file of {OLD_COMMIT}:tools/radio/fdtd869.py "
                                                  "(required, --check included: no git is run)")
    ap.add_argument("--dx", type=float, default=0.025)
    ap.add_argument("--threads", type=int, help="CPU threads (torch.set_num_threads)")
    ap.add_argument("--json", help="write the report here")
    args = ap.parse_args()
    if args.threads:
        torch.set_num_threads(args.threads)
    if args.check:
        sys.exit(0 if self_test(args.old) else 1)
    if not (args.layout and args.inputs):
        ap.error("--layout and --inputs are required (or --check)")
    new = load_module("fdtd869_new", os.path.join(HERE, "fdtd869.py"))
    _, rec, fps = new.load_inputs(args.inputs)
    if rec["interiorDoors"] != "open":
        ap.error("the old builder had interior doors open: give the open record")
    raw, wing = read_json(args.layout)
    old = old_builder(args.old)
    report = {"layout": args.layout, "layoutSha256": hashlib.sha256(raw).hexdigest(), "inputs": args.inputs,
              "layoutFingerprint": fps["layoutFingerprint"], "interiorDoors": rec["interiorDoors"],
              "old": os.path.basename(args.old), "oldSha256": new.sha256(args.old)}
    report.update(compare(old, new, wing["layout"], wing["apartments"], rec, args.dx, lambda m: print(m, flush=True)))
    print(summary(report))
    if args.json:
        with open(args.json, "w") as fh:
            json.dump(report, fh, indent=1)
    sys.exit(0 if report["ok"] else 1)


if __name__ == "__main__":
    main()
