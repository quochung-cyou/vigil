"""S1 walls, doors and ceiling on the Replica renders (and the robot-rig renders), exactly as
pre-registered (docs/results/recon_eval_preregistration.md, section 4 S1). Internal results.

  python -I score_structure.py --set NAME --scene GT_DIR SITEMAP MANIFEST FRAMES_USED [--scene ...] --out SCORES.json
  python -I score_structure.py sets --gt-root runs/structure/replica --handheld runs/recon/replica-renders \
      --rig runs/rig/replica-renders --out DIR      (every Replica set with the runs that exist)

GT_DIR is gt_replica.py's output (gt.json, mesh_eval.npz); SITEMAP the product's site map in the
evaluation frame (RECON-EVAL's ours_sitemap.json); MANIFEST and FRAMES_USED the frames it used.

- Walls: each wall face the product publishes (a Wall's centre line offset by half its
  thickness to either side, kept where a room of the map lies beside it, as the lab's
  detected_from_map does: a probe 4 cm beyond the face inside a MappedRoom polygon) sampled every
  2 cm along its length and every 10 cm from 0.5 to 2.0 m height (map_quality.rs TSDF_BAND_M);
  the distance of each sample to the nearest wall-labelled ground-truth triangle (exact
  point-to-triangle, Open3D RaycastingScene). Gated: RMSE at most 3 cm. Reported beside it,
  ungated: the same without the samples within 0.3 m of a true door's opening (map_quality.rs
  DOORWAY_BAND_M), as the lab's sim scorer leaves doorways out.
- Doors: matched to the true doors by centre within 0.40 m (structure_score.rs: the nearest
  product door within 0.40 m of each true door), over the true doors the frames observed: at
  least half of a door's ground-truth points (sampled on its triangles every ~2 cm [D], seed 0)
  observed, a point observed when in at least one frame used it projects into the image at a
  depth within 3 m and the ground truth seen from that camera towards it is within 2 cm of it
  (the G1 rule; the ray is cast to the point itself rather than to its pixel's centre).
  Gated: recall at least 0.7.
- Ceiling: the product's measured ceiling (ceilingHeightM) within 5 cm of the median height of
  the ceiling-labelled faces; its bound (ceilingLowerBoundM) never above that height. Beside it,
  ungated: the lab's tolerance for a bound (one 3 cm voxel above the truth).

Fixed before any scoring [D]: a set's wall RMSE pools every sample of its scenes, its door
recall pools every observed door; per-scene values and per-scene verdicts are reported beside
the pooled ones. The ceiling rule holds for a set when it holds on each of its scenes.
"""
from __future__ import annotations

import argparse
import json
import math
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import numpy as np  # noqa: E402

import manifest as mf  # noqa: E402

STEP_M = 0.02
HEIGHTS_M = np.round(np.arange(0.5, 2.0 + 1e-9, 0.1), 3)
PROBE_M = 0.04
DOORWAY_BAND_M = 0.3
DOOR_MATCH_M = 0.40
OBSERVED_SHARE = 0.5
SEEN_TOL_M = 0.02
DOOR_SAMPLE_M2 = 0.02 * 0.02
WALL_RMSE_MAX_M = 0.03
DOOR_RECALL_MIN = 0.7
CEILING_TOL_M = 0.05
VOXEL_M = 0.03


def point_in_polygon(p, poly) -> bool:
    """Even-odd rule (vigil-contract layout.rs point_in_polygon)."""
    inside = False
    n = len(poly)
    for i in range(n):
        a, b = poly[i], poly[(i + n - 1) % n]
        if (a[1] > p[1]) != (b[1] > p[1]) and p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0]:
            inside = not inside
    return inside


def wall_face_samples(sitemap: dict, faces: list | None = None) -> np.ndarray:
    """(n, 2) floor points every 2 cm along each published room-side wall face; `faces`, when
    given, gets one (wall id, side, first sample, sample count) per face side."""
    rooms = [r["polygon"] for r in sitemap["rooms"]]
    out = []
    for w in sitemap["walls"]:
        a, b = np.array(w["a"], float), np.array(w["b"], float)
        length = float(np.linalg.norm(b - a))
        if length < 1e-6:
            continue
        d = (b - a) / length
        nrm = np.array([-d[1], d[0]])
        n = max(int(math.ceil(length / STEP_M)), 1)
        for side in (-1.0, 1.0):
            off = nrm * side * w["thicknessM"] / 2.0
            first = len(out)
            for k in range(n + 1):
                p = a + (b - a) * (k / n) + off
                probe = p + nrm * side * PROBE_M
                if any(point_in_polygon(probe, r) for r in rooms):
                    out.append(p)
            if faces is not None and len(out) > first:
                faces.append((w.get("id"), side, first, len(out) - first))
    return np.array(out, dtype=float).reshape(-1, 2)


def raycasting_scene(verts: np.ndarray, tris: np.ndarray):
    import open3d as o3d

    scene = o3d.t.geometry.RaycastingScene()
    scene.add_triangles(o3d.core.Tensor(verts.astype(np.float32)), o3d.core.Tensor(tris.astype(np.uint32)))
    return scene


def distances(scene, pts: np.ndarray) -> np.ndarray:
    import open3d as o3d

    if len(pts) == 0:
        return np.zeros(0)
    return scene.compute_distance(o3d.core.Tensor(pts.astype(np.float32))).numpy().astype(float)


def segment_distance(p: np.ndarray, a: np.ndarray, b: np.ndarray) -> np.ndarray:
    ab = b - a
    t = np.clip(((p - a) @ ab) / max(float(ab @ ab), 1e-12), 0.0, 1.0)
    return np.linalg.norm(p - (a + t[:, None] * ab), axis=1)


def door_opening(door: dict) -> tuple[np.ndarray, np.ndarray]:
    """The door's opening on the floor: its minimum-area rectangle's long axis."""
    c, w, yaw = np.array(door["centre"], float), door["width_m"], door["yaw"]
    u = np.array([math.cos(yaw), math.sin(yaw)])
    return c - u * w / 2, c + u * w / 2


def rmse(e: np.ndarray) -> float | None:
    return float(np.sqrt(np.mean(e * e))) if len(e) else None


def nearest_surface_classes(mesh: dict, classes: dict[int, str], pts: np.ndarray, e_wall: np.ndarray) -> dict:
    """Ungated: per class of the nearest ground-truth surface of any class, how many samples have
    it nearest and their distance to the nearest wall-labelled triangle (what the gated RMSE
    counts) beside their distance to that surface."""
    import open3d as o3d

    if len(pts) == 0:
        return {}
    scene = raycasting_scene(mesh["vertices"], mesh["triangles"])
    r = scene.compute_closest_points(o3d.core.Tensor(pts.astype(np.float32)))
    prim = r["primitive_ids"].numpy().astype(np.int64)
    d_any = np.linalg.norm(r["points"].numpy() - pts, axis=1)
    cls = np.array([classes.get(int(o), "?") for o in mesh["object_id"][prim]])
    out = {}
    for c in np.unique(cls):
        s = cls == c
        out[str(c)] = {"samples": int(s.sum()), "rms_to_wall_m": rmse(e_wall[s]), "rms_to_it_m": rmse(d_any[s])}
    return {"by_class": dict(sorted(out.items(), key=lambda kv: -kv[1]["samples"])), "rms_to_any_surface_m": rmse(d_any)}


def score_walls(sitemap: dict, mesh: dict, wall_ids: list[int], doors: list[dict], classes: dict[int, str] | None = None) -> dict:
    tri = mesh["triangles"][np.isin(mesh["object_id"], wall_ids)]
    faces: list = []
    xy = wall_face_samples(sitemap, faces)
    pts = np.concatenate([np.column_stack([xy, np.full(len(xy), z)]) for z in HEIGHTS_M]) if len(xy) else np.zeros((0, 3))
    if len(tri) == 0:
        return {"samples": int(len(pts)), "wall_triangles": 0, "errors": None}
    e = distances(raycasting_scene(mesh["vertices"], tri), pts)
    ez = e.reshape(len(HEIGHTS_M), len(xy)) if len(xy) else np.zeros((len(HEIGHTS_M), 0))
    wv = mesh["vertices"][np.unique(tri)]
    rows = [{"wall": wid, "side": side, "length_m": n * STEP_M, "rms_m": rmse(ez[:, s:s + n].ravel()),
             "a": xy[s].tolist(), "b": xy[s + n - 1].tolist()} for wid, side, s, n in faces]
    bounds = {"true_walls_xy": [wv[:, :2].min(axis=0).tolist(), wv[:, :2].max(axis=0).tolist()],
              "product_rooms_xy": [np.min([p for r in sitemap["rooms"] for p in r["polygon"]], axis=0).tolist(),
                                   np.max([p for r in sitemap["rooms"] for p in r["polygon"]], axis=0).tolist()] if sitemap["rooms"] else None}
    in_door = np.zeros(len(pts), bool)
    for d in doors:
        a, b = door_opening(d)
        in_door |= segment_distance(pts[:, :2], a, b) <= DOORWAY_BAND_M
    return {
        "samples": int(len(pts)), "faces_m": float(len(xy) * STEP_M), "wall_triangles": int(len(tri)),
        "rmse_m": rmse(e), "p90_m": float(np.quantile(e, 0.9)) if len(e) else None, "max_m": float(e.max()) if len(e) else None,
        "sq_sum": float(np.sum(e * e)), "doorways_left_out": {"samples": int((~in_door).sum()), "rmse_m": rmse(e[~in_door]),
                                                              "sq_sum": float(np.sum(e[~in_door] ** 2))},
        "faces": rows, "bounds": bounds,
        "nearest_surface_ungated": nearest_surface_classes(mesh, classes, pts, e) if classes else None,
    }


def sample_triangles(verts: np.ndarray, tris: np.ndarray, per_m2: float, rng) -> np.ndarray:
    p = verts[tris].astype(float)
    area = 0.5 * np.linalg.norm(np.cross(p[:, 1] - p[:, 0], p[:, 2] - p[:, 0]), axis=1)
    n = max(int(round(area.sum() * per_m2)), 1)
    k = rng.choice(len(tris), size=n, p=area / area.sum()) if area.sum() > 0 else np.zeros(n, int)
    r1, r2 = rng.random(n), rng.random(n)
    s = np.sqrt(r1)
    return (1 - s)[:, None] * p[k, 0] + (s * (1 - r2))[:, None] * p[k, 1] + (s * r2)[:, None] * p[k, 2]


def observed(points: np.ndarray, frames: list[dict], scene) -> np.ndarray:
    """Per point, whether some frame sees it (in the image, within 3 m, not hidden by more than 2 cm)."""
    import open3d as o3d

    seen = np.zeros(len(points), bool)
    for fr in frames:
        T = fr["T_eval_cam"]
        cam = (points - T[:3, 3]) @ T[:3, :3]  # eval -> camera: R^T (p - t)
        z = cam[:, 2]
        with np.errstate(divide="ignore", invalid="ignore"):
            u = fr["fx"] * cam[:, 0] / z + fr["cx"]
            v = fr["fy"] * cam[:, 1] / z + fr["cy"]
        # OpenCV: integer pixel coordinates are centres, so the image spans [-0.5, w - 0.5).
        cand = (~seen) & (z > 0) & (z <= mf.MAX_DEPTH_M) & (u >= -0.5) & (u < fr["width"] - 0.5) & (v >= -0.5) & (v < fr["height"] - 0.5)
        idx = np.flatnonzero(cand)
        if len(idx) == 0:
            continue
        o = np.repeat(T[:3, 3][None], len(idx), axis=0)
        dvec = points[idx] - o
        dist = np.linalg.norm(dvec, axis=1)
        rays = np.hstack([o, dvec / dist[:, None]]).astype(np.float32)
        hit = scene.cast_rays(o3d.core.Tensor(rays))["t_hit"].numpy().astype(float)
        seen[idx[np.abs(hit - dist) <= SEEN_TOL_M]] = True
    return seen


def score_doors(sitemap: dict, gt: dict, mesh: dict, frames: list[dict]) -> dict:
    full = raycasting_scene(mesh["vertices"], mesh["triangles"])
    rng = np.random.default_rng(0)
    product = [np.array(d["centre"], float) for d in sitemap["doors"]]
    rows = []
    for d in gt["doors"]:
        tri = mesh["triangles"][mesh["object_id"] == d["id"]]
        pts = sample_triangles(mesh["vertices"], tri, 1.0 / DOOR_SAMPLE_M2, rng) if len(tri) else np.zeros((0, 3))
        share = float(observed(pts, frames, full).mean()) if len(pts) else 0.0
        c = np.array(d["centre"], float)
        dist = min((float(np.linalg.norm(p - c)) for p in product), default=math.inf)
        rows.append({"id": d["id"], "centre": d["centre"], "width_m": d["width_m"], "observed_share": share,
                     "observed": share >= OBSERVED_SHARE, "nearest_product_door_m": dist if math.isfinite(dist) else None,
                     "found": dist < DOOR_MATCH_M})
    obs = [r for r in rows if r["observed"]]
    return {"true_doors": len(rows), "observed": len(obs), "found": sum(r["found"] for r in obs),
            "recall": (sum(r["found"] for r in obs) / len(obs)) if obs else None, "product_doors": len(product), "doors": rows}


def score_ceiling(sitemap: dict, gt: dict) -> dict:
    truth = gt["ceiling"]["median_z_m"]
    h, b = sitemap.get("ceilingHeightM"), sitemap.get("ceilingLowerBoundM")
    out = {"true_m": truth, "measured_m": h, "lower_bound_m": b}
    if truth is None:
        return {**out, "holds": None, "why": "no ceiling-labelled faces"}
    out["measured_error_m"] = None if h is None else h - truth
    out["measured_ok"] = None if h is None else abs(h - truth) <= CEILING_TOL_M
    out["bound_ok"] = None if b is None else b <= truth
    out["bound_ok_within_a_voxel"] = None if b is None else b <= truth + VOXEL_M
    out["holds"] = all(v is not False for v in (out["measured_ok"], out["bound_ok"]))
    out["published"] = "measured" if h is not None else ("bound" if b is not None else "none")
    return out


def score_scene(gt_dir: Path, sitemap: dict, man: dict, frames: list[dict]) -> dict:
    gt = json.loads((gt_dir / "gt.json").read_text())
    z = np.load(gt_dir / "mesh_eval.npz")
    mesh = {"vertices": z["vertices"].astype(float), "triangles": z["triangles"], "object_id": z["object_id"]}
    wall_ids = [i["id"] for i in gt["instances"] if i["class"] == "wall"]
    classes = {int(i["id"]): i["class"] for i in gt["instances"]}
    coincide = (gt.get("coincidence") or {}).get("coincide")
    walls = score_walls(sitemap, mesh, wall_ids, gt["doors"], classes)
    if walls["samples"] == 0:
        walls["note"] = "the map publishes no room-side wall face"
    return {"scene": gt["scene"], "coincide": coincide, "frames_used": len(frames),
            "walls": walls, "doors": score_doors(sitemap, gt, mesh, frames),
            "ceiling": score_ceiling(sitemap, gt)}


def pooled(rows: list[dict]) -> dict:
    """The set's verdicts: pooled wall RMSE and door recall, the ceiling rule on every scene;
    scenes whose labelled ground truth does not coincide with the renders' mesh are left out and named."""
    kept = [r for r in rows if r["coincide"] is not False]
    left_out = [r["scene"] for r in rows if r["coincide"] is False]
    n = sum(r["walls"]["samples"] for r in kept if r["walls"].get("rmse_m") is not None)
    sq = sum(r["walls"]["sq_sum"] for r in kept if r["walls"].get("rmse_m") is not None)
    n2 = sum(r["walls"]["doorways_left_out"]["samples"] for r in kept if r["walls"].get("rmse_m") is not None)
    sq2 = sum(r["walls"]["doorways_left_out"]["sq_sum"] for r in kept if r["walls"].get("rmse_m") is not None)
    obs = sum(r["doors"]["observed"] for r in kept)
    found = sum(r["doors"]["found"] for r in kept)
    wall_rmse = math.sqrt(sq / n) if n else None
    recall = found / obs if obs else None
    ceil = [r["ceiling"]["holds"] for r in kept if r["ceiling"].get("holds") is not None]
    return {
        "scenes": [r["scene"] for r in kept], "left_out_not_coinciding": left_out,
        "walls": {"samples": n, "rmse_m": wall_rmse, "pass": None if wall_rmse is None else wall_rmse <= WALL_RMSE_MAX_M,
                  "scenes_without_wall_faces": [r["scene"] for r in kept if r["walls"]["samples"] == 0],
                  "per_scene_pass": {r["scene"]: (r["walls"]["rmse_m"] <= WALL_RMSE_MAX_M) if r["walls"].get("rmse_m") is not None else None for r in kept},
                  "doorways_left_out_rmse_m": math.sqrt(sq2 / n2) if n2 else None},
        "doors": {"observed": obs, "found": found, "recall": recall, "pass": None if recall is None else recall >= DOOR_RECALL_MIN,
                  "per_scene_recall": {r["scene"]: r["doors"]["recall"] for r in kept}},
        "ceiling": {"pass": all(ceil) if ceil else None, "scenes_checked": len(ceil),
                    "published": {r["scene"]: r["ceiling"].get("published") for r in kept}},
    }


REPLICA_SCENES = ["room0", "room1", "room2", "office0", "office1", "office2", "office3", "office4"]


def replica_sets(gt_root: Path, handheld: Path, rig: Path) -> dict[str, list[tuple[str, str, str, str]]]:
    """The S1 sets on Replica with the runs that exist: handheld keyframes
    (<handheld>/<scene>/gt/keyframes/) and each rig (<rig>/<scene>/<robot|person>/, its run in run/)."""
    sets = {"replica handheld keyframes": [], "replica robot rig, rendered": [], "replica person rig, rendered": []}
    for s in REPLICA_SCENES:
        g = gt_root / s / "gt"
        if not (g / "gt.json").exists():
            continue
        k = handheld / s / "gt" / "keyframes"
        if (k / "ours_sitemap.json").exists():
            sets["replica handheld keyframes"].append((str(g), str(k / "ours_sitemap.json"), str(handheld / s / "manifest.json"), str(k / "frames_used.json")))
        for name in ("robot", "person"):
            d = rig / s / name
            if (d / "run" / "ours_sitemap.json").exists():
                sets[f"replica {name} rig, rendered"].append((str(g), str(d / "run" / "ours_sitemap.json"), str(d / "manifest.json"), str(d / "run" / "frames_used.json")))
    return sets


def run_set(name: str, scenes: list, out: Path) -> dict:
    rows = []
    for gt_dir, sm, man_path, used in scenes:
        man = mf.load(man_path)
        rows.append({**score_scene(Path(gt_dir), json.loads(Path(sm).read_text()), man, mf.frames_used(man, used)),
                     "inputs": {"gt": gt_dir, "sitemap": sm, "manifest": man_path, "frames_used": used}})
    doc = {"set": name, "internal": True, "scenes": rows, "set_verdicts": pooled(rows)}
    out.write_text(json.dumps(doc, indent=1))
    return doc


def cmd_sets(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(prog="score_structure.py sets")
    ap.add_argument("--gt-root", required=True)
    ap.add_argument("--handheld", required=True)
    ap.add_argument("--rig", required=True)
    ap.add_argument("--out", required=True)
    a = ap.parse_args(argv)
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    for name, scenes in replica_sets(Path(a.gt_root), Path(a.handheld), Path(a.rig)).items():
        if scenes:
            v = run_set(f"{name} ({len(scenes)} of 8 scenes)", scenes, out / (name.replace(" ", "_").replace(",", "") + ".json"))["set_verdicts"]
            print(json.dumps({name: {"scenes": v["scenes"], "wall_rmse_m": v["walls"]["rmse_m"], "door_recall": v["doors"]["recall"],
                                     "ceiling_pass": v["ceiling"]["pass"]}}))
    return 0


def main(argv=None) -> int:
    argv = sys.argv[1:] if argv is None else argv
    if argv[:1] == ["sets"]:
        return cmd_sets(argv[1:])
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--set", required=True)
    ap.add_argument("--scene", nargs=4, action="append", required=True, metavar=("GT_DIR", "SITEMAP", "MANIFEST", "FRAMES_USED"))
    ap.add_argument("--out", required=True)
    a = ap.parse_args(argv)
    out = run_set(a.set, a.scene, Path(a.out))
    print(json.dumps(out["set_verdicts"], indent=1))
    return 0


if __name__ == "__main__":
    sys.exit(main())
