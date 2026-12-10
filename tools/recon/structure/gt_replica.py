"""Ground truth for S1 (walls, doors, ceiling) and O1 (objects) from Replica v1.0's semantic mesh,
in the evaluation frame (docs/results/recon_eval_preregistration.md, sections 3 and 4).
Internal results only (Replica's terms; the data-use rule of 2026-11-14).

  python -I gt_replica.py check   --semantic SCENE/habitat/mesh_semantic.ply --render Replica/<scene>_mesh.ply --out CHECK.json
  python -I gt_replica.py extract --semantic SCENE/habitat/mesh_semantic.ply --info SCENE/habitat/info_semantic.json \
      --manifest MANIFEST.json --scene room0 --out DIR [--check CHECK.json]
  python -I gt_replica.py all --replica REPLICA_DIR --renders RENDERS_DIR --manifests runs/recon/replica-renders --out DIR [--scenes room0,...]

check: the pre-registered coincidence rule (section 3): the semantic mesh must coincide with the
mesh the renders were made from, "mean distance of one's vertices to the other under 1 mm [D]",
as raw coordinates (no alignment is fitted). Measured both ways (each mesh's vertices to the
other's triangles, exact point-to-triangle distances, Open3D RaycastingScene); the rule is read
as holding when both means are under 1 mm.

extract: per object instance (the semantic mesh's face object_id), its class (info_semantic.json)
and the product kind of the frozen table (KIND_OF_CLASS, never extended); its box: the
minimum-area rectangle of its vertices projected on the floor, z from its lowest to its highest
vertex; the wall-labelled triangles; the doors (centre and width along the wall: the long side of
the door's minimum-area rectangle); the ceiling height (median z of the ceiling-labelled faces'
centroids). Everything through the manifest's T_eval_from_dataset. Writes DIR/gt.json and
DIR/mesh_eval.npz (every triangle in the evaluation frame with its object id, for the scorers).
"""
from __future__ import annotations

import argparse
import hashlib
import json
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import numpy as np  # noqa: E402

import boxes  # noqa: E402
import manifest as mf  # noqa: E402
import ply  # noqa: E402

FORMAT = "vigil-recon-gt/1"
COINCIDE_M = 0.001

# Pre-registered, frozen (section 4 O1): Replica class -> product kind. Wardrobe: "(none expected)".
KIND_OF_CLASS = {
    "bed": "Bed", "toilet": "Toilet", "sink": "Sink", "indoor-plant": "Plant", "sofa": "Sofa",
    "table": "Table", "desk": "Table", "chair": "chair", "nightstand": "Nightstand",
}
# "Bathtub, shower and cabinet instances are scored as 'no product kind'" (exact names).
NO_PRODUCT_KIND = {"bathtub", "shower", "cabinet"}
WALL, DOOR, CEILING = "wall", "door", "ceiling"

# NICE-SLAM's render scene name -> Replica v1.0 scene directory (room0 <-> room_0, office0 <-> office_0, ...).
SCENES = {f"room{i}": f"room_{i}" for i in range(3)} | {f"office{i}": f"office_{i}" for i in range(5)}


def sha256(path: Path) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for b in iter(lambda: f.read(1 << 20), b""):
            h.update(b)
    return h.hexdigest()


def load_faces(path: Path):
    """Vertices (n, 3), the faces as stored, and each face's object id (or None)."""
    m = ply.read(path)
    v = m["vertex"]
    verts = np.stack([v["x"], v["y"], v["z"]], axis=1).astype(np.float64)
    f = m["face"]
    key = "vertex_indices" if "vertex_indices" in f else "vertex_index"
    return verts, f[key], (np.asarray(f["object_id"]) if "object_id" in f else None)


def load_mesh(path: Path) -> tuple[np.ndarray, np.ndarray, np.ndarray | None]:
    """Vertices (n, 3), triangles (m, 3) and each triangle's object id (or None)."""
    verts, faces, fobj = load_faces(path)
    tris, src = ply.triangles(faces)
    return verts, tris, (fobj[src] if fobj is not None else None)


def transform(T: np.ndarray, pts: np.ndarray) -> np.ndarray:
    return pts @ T[:3, :3].T + T[:3, 3]


def mean_distance(points: np.ndarray, verts: np.ndarray, tris: np.ndarray) -> dict:
    """Exact distances from points to a triangle mesh (Open3D RaycastingScene.compute_distance)."""
    import open3d as o3d

    scene = o3d.t.geometry.RaycastingScene()
    scene.add_triangles(o3d.core.Tensor(verts.astype(np.float32)), o3d.core.Tensor(tris.astype(np.uint32)))
    d = scene.compute_distance(o3d.core.Tensor(points.astype(np.float32))).numpy().astype(float)
    return {"points": int(len(d)), "mean_m": float(d.mean()), "median_m": float(np.median(d)),
            "p99_m": float(np.quantile(d, 0.99)), "max_m": float(d.max())}


def cmd_check(args) -> int:
    sv, st, _ = load_mesh(Path(args.semantic))
    rv, rt, _ = load_mesh(Path(args.render))
    a = mean_distance(sv, rv, rt)
    b = mean_distance(rv, sv, st)
    out = {
        "rule": "mean distance of one's vertices to the other under 1 mm, both ways, raw coordinates",
        "semantic": {"path": args.semantic, "sha256": sha256(Path(args.semantic)), "vertices": len(sv), "triangles": len(st)},
        "render": {"path": args.render, "sha256": sha256(Path(args.render)), "vertices": len(rv), "triangles": len(rt)},
        "semantic_to_render": a, "render_to_semantic": b,
        "coincide": bool(a["mean_m"] < COINCIDE_M and b["mean_m"] < COINCIDE_M),
    }
    Path(args.out).write_text(json.dumps(out, indent=1))
    print(json.dumps({"semantic_to_render_mean_m": a["mean_m"], "render_to_semantic_mean_m": b["mean_m"], "coincide": out["coincide"]}))
    return 0


def object_classes(info: dict) -> dict[int, str]:
    """Object id -> class name, from info_semantic.json's "objects" (class_name), else its
    "id_to_label" with "classes"."""
    out = {}
    for o in info.get("objects", []):
        if "class_name" in o:
            out[int(o["id"])] = o["class_name"]
    if not out and "id_to_label" in info:
        names = {int(c["id"]): c["name"] for c in info["classes"]}
        for i, c in enumerate(info["id_to_label"]):
            if int(c) in names:
                out[i] = names[int(c)]
    return out


def instances(verts: np.ndarray, tris: np.ndarray, obj: np.ndarray, classes: dict[int, str]) -> list[dict]:
    rows = []
    for oid in np.unique(obj):
        name = classes.get(int(oid))
        if name is None:
            continue
        sel = tris[obj == oid]
        pts = verts[np.unique(sel)]
        rows.append({
            "id": int(oid), "class": name, "kind": KIND_OF_CLASS.get(name),
            "no_product_kind": name in NO_PRODUCT_KIND, "box": boxes.box_of_points(pts),
            "vertices": int(len(pts)), "triangles": int(len(sel)),
        })
    return rows


def ceiling_height(verts: np.ndarray, faces) -> dict:
    """Median z of the ceiling-labelled faces' centroids (the faces as stored, Replica's quads),
    and, ungated, the area-weighted median."""
    if len(faces) == 0:
        return {"faces": 0, "median_z_m": None, "area_weighted_median_z_m": None}
    zc = np.array([verts[np.asarray(f), 2].mean() for f in faces]) if not isinstance(faces, np.ndarray) else verts[faces][:, :, 2].mean(axis=1)
    tris, src = ply.triangles(faces)
    p = verts[tris]
    area = np.bincount(src, weights=0.5 * np.linalg.norm(np.cross(p[:, 1] - p[:, 0], p[:, 2] - p[:, 0]), axis=1), minlength=len(faces))
    order = np.argsort(zc)
    cum = np.cumsum(area[order])
    awm = float(zc[order][np.searchsorted(cum, cum[-1] / 2)]) if cum[-1] > 0 else None
    return {"faces": int(len(faces)), "median_z_m": float(np.median(zc)), "area_weighted_median_z_m": awm,
            "spread_m": [float(np.quantile(zc, 0.05)), float(np.quantile(zc, 0.95))]}


def cmd_extract(args) -> int:
    man = mf.load(args.manifest)
    T = man["T_eval_from_dataset"]
    sem = Path(args.semantic)
    verts_d, faces, fobj = load_faces(sem)
    if fobj is None:
        raise SystemExit(f"{sem}: faces carry no object_id")
    tris, src = ply.triangles(faces)
    obj = fobj[src]
    info = json.loads(Path(args.info).read_text())
    classes = object_classes(info)
    verts = transform(T, verts_d)
    inst = instances(verts, tris, obj, classes)
    found: dict[str, int] = {}
    for r in inst:
        found[r["class"]] = found.get(r["class"], 0) + 1
    by_class = {}
    for r in inst:
        by_class.setdefault(r["class"], []).append(r["id"])
    def ids_of(names):
        return [i for n in names for i in by_class.get(n, [])]

    ceiling_faces = np.flatnonzero(np.isin(fobj, ids_of([CEILING])))
    ceiling_sel = faces[ceiling_faces] if isinstance(faces, np.ndarray) else [faces[i] for i in ceiling_faces]
    doors = [{"id": r["id"], "centre": r["box"]["centre"], "width_m": r["box"]["size"][0], "thickness_m": r["box"]["size"][1],
              "yaw": r["box"]["yaw"], "z": r["box"]["z"]} for r in inst if r["class"] == DOOR]
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    np.savez_compressed(out / "mesh_eval.npz", vertices=verts.astype(np.float32), triangles=tris.astype(np.int32), object_id=obj.astype(np.int32))
    kinds: dict[str, int] = {}
    for r in inst:
        if r["kind"]:
            kinds[r["kind"]] = kinds.get(r["kind"], 0) + 1
    gt = {
        "format": FORMAT, "scene": args.scene, "replica_scene": SCENES.get(args.scene),
        "internal": True,
        "sources": {"semantic": str(sem), "semantic_sha256": sha256(sem), "info": args.info, "info_sha256": sha256(Path(args.info)),
                    "manifest": args.manifest, "manifest_sha256": sha256(Path(args.manifest))},
        "T_eval_from_dataset": T.tolist(),
        "coincidence": json.loads(Path(args.check).read_text()) if args.check else None,
        "classes_found": dict(sorted(found.items())),
        "unmapped_classes": sorted(n for n in found if n not in KIND_OF_CLASS and n not in NO_PRODUCT_KIND),
        "kind_counts": dict(sorted(kinds.items())),
        "instances": inst,
        "walls": {"class": WALL, "triangles": int(np.isin(obj, ids_of([WALL])).sum())},
        "doors": doors,
        "ceiling": ceiling_height(verts, ceiling_sel),
        "mesh_eval": "mesh_eval.npz",
    }
    (out / "gt.json").write_text(json.dumps(gt, indent=1))
    print(json.dumps({"scene": args.scene, "instances": len(inst), "kinds": kinds, "doors": len(doors), "ceiling_m": gt["ceiling"]["median_z_m"]}))
    return 0


def cmd_all(args) -> int:
    """check, then extract, for every scene: REPLICA/<room_0>/habitat/..., RENDERS/<room0>_mesh.ply,
    MANIFESTS/<room0>/manifest.json -> OUT/<room0>/{coincidence.json, gt/}."""
    summary = {}
    for scene in (args.scenes.split(",") if args.scenes else list(SCENES)):
        rs = Path(args.replica) / SCENES[scene] / "habitat"
        out = Path(args.out) / scene
        out.mkdir(parents=True, exist_ok=True)
        check = out / "coincidence.json"
        cmd_check(argparse.Namespace(semantic=str(rs / "mesh_semantic.ply"), render=str(Path(args.renders) / f"{scene}_mesh.ply"), out=str(check)))
        cmd_extract(argparse.Namespace(semantic=str(rs / "mesh_semantic.ply"), info=str(rs / "info_semantic.json"),
                                       manifest=str(Path(args.manifests) / scene / "manifest.json"), scene=scene,
                                       out=str(out / "gt"), check=str(check)))
        gt = json.loads((out / "gt" / "gt.json").read_text())
        c = gt["coincidence"]
        summary[scene] = {"semantic_to_render_mean_m": c["semantic_to_render"]["mean_m"], "render_to_semantic_mean_m": c["render_to_semantic"]["mean_m"],
                          "coincide": c["coincide"], "kinds": gt["kind_counts"], "doors": len(gt["doors"]), "ceiling_m": gt["ceiling"]["median_z_m"],
                          "classes": gt["classes_found"]}
    (Path(args.out) / "summary.json").write_text(json.dumps(summary, indent=1))
    return 0


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    al = sub.add_parser("all")
    al.add_argument("--replica", required=True, help="the directory holding room_0, office_0, ...")
    al.add_argument("--renders", required=True, help="the directory holding room0_mesh.ply, ...")
    al.add_argument("--manifests", required=True, help="runs/recon/replica-renders")
    al.add_argument("--out", required=True)
    al.add_argument("--scenes", default="")
    c = sub.add_parser("check")
    c.add_argument("--semantic", required=True)
    c.add_argument("--render", required=True)
    c.add_argument("--out", required=True)
    e = sub.add_parser("extract")
    e.add_argument("--semantic", required=True)
    e.add_argument("--info", required=True)
    e.add_argument("--manifest", required=True)
    e.add_argument("--scene", required=True)
    e.add_argument("--out", required=True)
    e.add_argument("--check", default="")
    a = ap.parse_args(argv)
    return {"check": cmd_check, "extract": cmd_extract, "all": cmd_all}[a.cmd](a)


if __name__ == "__main__":
    sys.exit(main())
