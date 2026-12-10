"""Depth renders of a scanned scene from the robot's rig and from a person-height
rig along the same path: the sensor-gap measurement of
docs/results/recon_eval_preregistration.md ("Sensor gap").

    python -I tools/recon/render_rig.py --mesh MESH --manifest MANIFEST.json --rig RIG.json --out DIR [--rigs robot,person]

MESH is the scene's ground-truth mesh in its dataset frame; MANIFEST a frame
manifest of the same scene (for its T_eval_from_dataset: the evaluation
frame, floor at z = 0); RIG the product's rig (`vigil_recon_eval --rig`).
Writes DIR/robot and DIR/person (or only the rigs --rigs names), each a frame manifest (format
vigil-recon-frames/1) of noise-free planar depth PNGs (millimetres), and
DIR/path.json.

The path, as pre-registered:
- the C1's plane (RIG lidar_height_m) sliced out of the mesh: cells of the
  4 cm grid [D: the product's map resolution] with ground-truth surface within
  2 cm of the plane are obstacles; cells with floor surface (within 2 cm of
  z = 0) and no obstacle within the explorer's planning radius (0.30 m,
  ExploreConfig::default) are free;
- waypoints on a 1.0 m grid [D] in the largest free region (the free cell
  nearest each grid node, if within half a node spacing), visited in
  nearest-neighbour order (by path length over the free cells) from the
  waypoint nearest the region's centroid; travel along the shortest free path;
- a frame every 0.25 m of travel heading along it, and at each waypoint eight
  frames 45° apart (the product's keyframe spacing; explore.rs turns at goals).

The robot rig: the base at the path pose, the camera at the product's mount
(RIG mount_m in the base frame, tilted up tilt_deg). The person rig: the same
floor position and heading, 1.4 m up [D], level. Both use the D435 product
mode's intrinsics from RIG, out to RIG max_depth_m.
"""

from __future__ import annotations

import argparse
import heapq
import json
import math
import sys
from collections import deque
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parent))
import meshio  # noqa: E402

CELL_M = 0.04
SLICE_TOL_M = 0.02
PLANNING_RADIUS_M = 0.30  # vigil-mapping explore.rs ExploreConfig::default().planning_radius_m
WAYPOINT_SPACING_M = 1.0
STEP_M = 0.25  # SlamConfig::default().keyframe_dist_m
TURN_DEG = 45.0  # SlamConfig::default().keyframe_angle_rad
PERSON_HEIGHT_M = 1.4
THREADS = 2


def grid_of(points: np.ndarray, lo: np.ndarray, shape) -> np.ndarray:
    g = np.zeros(shape, bool)
    ij = np.floor((points[:, :2] - lo) / CELL_M).astype(int)
    ok = (ij[:, 0] >= 0) & (ij[:, 1] >= 0) & (ij[:, 0] < shape[0]) & (ij[:, 1] < shape[1])
    g[ij[ok, 0], ij[ok, 1]] = True
    return g


def free_space(points: np.ndarray, plane_m: float):
    lo = points[:, :2].min(0) - 0.5
    hi = points[:, :2].max(0) + 0.5
    shape = tuple(np.ceil((hi - lo) / CELL_M).astype(int))
    obstacle = grid_of(points[np.abs(points[:, 2] - plane_m) <= SLICE_TOL_M], lo, shape)
    floor = grid_of(points[np.abs(points[:, 2]) <= SLICE_TOL_M], lo, shape)
    from scipy.ndimage import distance_transform_edt, label

    clear = distance_transform_edt(~obstacle) * CELL_M > PLANNING_RADIUS_M
    free = floor & clear
    lab, n = label(free)
    if n == 0:
        raise SystemExit("no free floor at the robot's planning radius")
    sizes = np.bincount(lab.ravel())[1:]
    region = lab == (1 + int(np.argmax(sizes)))
    return lo, region


def bfs(region: np.ndarray, start: tuple[int, int]) -> np.ndarray:
    dist = np.full(region.shape, -1, int)
    dist[start] = 0
    q = deque([start])
    while q:
        i, j = q.popleft()
        for di, dj in ((1, 0), (-1, 0), (0, 1), (0, -1)):
            a, b = i + di, j + dj
            if 0 <= a < region.shape[0] and 0 <= b < region.shape[1] and region[a, b] and dist[a, b] < 0:
                dist[a, b] = dist[i, j] + 1
                q.append((a, b))
    return dist


def walk_back(dist: np.ndarray, end: tuple[int, int]) -> list[tuple[int, int]]:
    path = [end]
    while dist[path[-1]] > 0:
        i, j = path[-1]
        for di, dj in ((1, 0), (-1, 0), (0, 1), (0, -1)):
            a, b = i + di, j + dj
            if 0 <= a < dist.shape[0] and 0 <= b < dist.shape[1] and dist[a, b] == dist[i, j] - 1:
                path.append((a, b))
                break
    return path[::-1]


def plan(lo: np.ndarray, region: np.ndarray) -> list[tuple[float, float, float, str]]:
    """Base poses (x, y, heading, kind) along the pre-registered path."""
    cells = np.argwhere(region)
    centre = cells.mean(0)
    step = int(round(WAYPOINT_SPACING_M / CELL_M))
    waypoints = []
    for gi in range(region.shape[0] // step + 1):
        for gj in range(region.shape[1] // step + 1):
            node = np.array([gi * step, gj * step])
            d = np.linalg.norm(cells - node, axis=1)
            k = int(np.argmin(d))
            if d[k] * CELL_M <= WAYPOINT_SPACING_M / 2:
                waypoints.append(tuple(cells[k]))
    waypoints = sorted(set(waypoints))
    cur = min(waypoints, key=lambda w: np.linalg.norm(np.array(w) - centre))
    todo = set(waypoints) - {cur}
    poses = []
    xy = lambda c: (lo[0] + (c[0] + 0.5) * CELL_M, lo[1] + (c[1] + 0.5) * CELL_M)
    heading = 0.0

    def spin(c, heading):
        x, y = xy(c)
        for k in range(int(round(360 / TURN_DEG))):
            poses.append((x, y, heading + math.radians(k * TURN_DEG), "turn"))

    spin(cur, heading)
    while todo:
        dist = bfs(region, cur)
        reach = [w for w in todo if dist[w] >= 0]
        if not reach:
            break
        nxt = min(reach, key=lambda w: dist[w])
        path = walk_back(dist, nxt)
        pts = np.array([xy(c) for c in path])
        seg = np.linalg.norm(np.diff(pts, axis=0), axis=1)
        s = np.concatenate([[0], np.cumsum(seg)])
        for d in np.arange(STEP_M, s[-1], STEP_M):
            k = min(int(np.searchsorted(s, d)), len(pts) - 1)
            a, b = pts[max(k - 1, 0)], pts[k]
            heading = math.atan2(b[1] - a[1], b[0] - a[0]) if np.linalg.norm(b - a) > 0 else heading
            poses.append((float(b[0]), float(b[1]), heading, "travel"))
        spin(nxt, heading)
        todo.discard(nxt)
        cur = nxt
    return poses


def camera(base, rig: dict, person: bool) -> np.ndarray:
    """Camera-to-world (OpenCV axes) of a rig at base pose (x, y, heading)."""
    x, y, th = base
    c, s = math.cos(th), math.sin(th)
    if person:
        pos, tilt = np.array([x, y, PERSON_HEIGHT_M]), 0.0
    else:
        m = rig["mount_m"]
        pos, tilt = np.array([x + c * m[0] - s * m[1], y + s * m[0] + c * m[1], m[2]]), math.radians(rig["tilt_deg"])
    st, ct = math.sin(tilt), math.cos(tilt)
    axis = np.array([ct * c, ct * s, st])
    right = np.array([s, -c, 0.0])
    down = np.array([st * c, st * s, -ct])
    T = np.eye(4)
    T[:3, 0], T[:3, 1], T[:3, 2], T[:3, 3] = right, down, axis, pos
    return T


def render(scene, T: np.ndarray, rig: dict) -> np.ndarray:
    import open3d as o3d

    w, h = rig["width"], rig["height"]
    u, v = np.meshgrid(np.arange(w), np.arange(h))
    d = np.stack([(u - rig["cx"]) / rig["fx"], (v - rig["cy"]) / rig["fy"], np.ones((h, w))], -1).reshape(-1, 3)
    dirs = d @ T[:3, :3].T
    n = np.linalg.norm(dirs, axis=1, keepdims=True)
    rays = np.concatenate([np.tile(T[:3, 3], (len(d), 1)), dirs / n], 1).astype(np.float32)
    t = scene.cast_rays(o3d.core.Tensor(rays), nthreads=THREADS)["t_hit"].numpy()
    z = t / n[:, 0]
    z[~np.isfinite(z) | (z > rig["max_depth_m"])] = 0
    return z.reshape(h, w)


def lidar_scan(scene, base, rig: dict) -> list[float | None]:
    """The C1's revolution at a base pose (Amendment 2): one horizontal ray per
    RIG lidar_step_deg from the scanner (RIG lidar_mount_xy_m on the base, at
    lidar_height_m), CCW from the base's heading; the first hit within
    lidar_max_range_m, else None (no return)."""
    import open3d as o3d

    x, y, th = base
    c, s = math.cos(th), math.sin(th)
    mx, my = rig["lidar_mount_xy_m"]
    o = np.array([x + c * mx - s * my, y + s * mx + c * my, rig["lidar_height_m"]])
    n = int(round(360.0 / rig["lidar_step_deg"]))
    a = th + np.radians(np.arange(n) * rig["lidar_step_deg"])
    rays = np.concatenate([np.tile(o, (n, 1)), np.stack([np.cos(a), np.sin(a), np.zeros(n)], 1)], 1).astype(np.float32)
    t = scene.cast_rays(o3d.core.Tensor(rays), nthreads=THREADS)["t_hit"].numpy()
    return [float(v) if np.isfinite(v) and v <= rig["lidar_max_range_m"] else None for v in t]


RIGS = ("robot", "person")


def rig_names(spec: str) -> tuple[str, ...]:
    """The rigs named in `spec` ("robot,person"), in RIGS order; an unknown or empty name is an error."""
    names = [s.strip() for s in spec.split(",")]
    bad = [n for n in names if n not in RIGS]
    if bad or not names:
        raise SystemExit(f"--rigs: {', '.join(bad) or 'none named'}; choose from {', '.join(RIGS)}")
    return tuple(n for n in RIGS if n in names)


def main(argv: list[str]) -> int:
    import open3d as o3d
    from PIL import Image

    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--mesh", type=Path, required=True)
    ap.add_argument("--manifest", type=Path, required=True)
    ap.add_argument("--rig", type=Path, required=True)
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--rigs", default="robot,person", help="comma-separated rigs to render (robot, person); Amendment 2 renders ARKitScenes with the robot rig only")
    a = ap.parse_args(argv)
    if a.out.exists():
        ap.error(f"{a.out} exists")
    rigs = rig_names(a.rigs)
    src = json.loads(a.manifest.read_text())
    rig = json.loads(a.rig.read_text())
    T_eval = np.array(src["T_eval_from_dataset"]).reshape(4, 4)
    mesh = meshio.read_mesh(a.mesh)
    mesh.transform(T_eval)
    o3d.utility.random.seed(0)
    pts = np.asarray(mesh.sample_points_uniformly(number_of_points=3_000_000).points)
    lo, region = free_space(pts, rig["lidar_height_m"])
    poses = plan(lo, region)
    scene = o3d.t.geometry.RaycastingScene(nthreads=THREADS)
    scene.add_triangles(o3d.t.geometry.TriangleMesh.from_legacy(mesh))
    a.out.mkdir(parents=True)
    (a.out / "path.json").write_text(json.dumps({"poses": poses, "freeCells": int(region.sum()), "cellM": CELL_M}, indent=0))
    for name in rigs:
        d = a.out / name
        (d / "depth").mkdir(parents=True)
        frames = []
        for i, base in enumerate(poses):
            T = camera(base[:3], rig, name == "person")
            z = render(scene, T, rig)
            p = d / "depth" / f"{i:05d}.png"
            Image.fromarray(np.clip(np.round(z * 1000), 0, 65535).astype(np.uint16)).save(p)
            fr = {
                "index": i, "t": i * 0.1, "depth": str(p), "depth_scale": 1000.0, "rgb": None,
                "width": rig["width"], "height": rig["height"], "fx": rig["fx"], "fy": rig["fy"], "cx": rig["cx"], "cy": rig["cy"],
                "T_eval_cam": [float(x) for x in T.reshape(-1)],
            }
            if name == "robot":
                fr["scan"] = {"ranges_m": lidar_scan(scene, base[:3], rig), "step_deg": rig["lidar_step_deg"], "base": [float(v) for v in base[:3]]}
            frames.append(fr)
        m = {
            "format": "vigil-recon-frames/1",
            "dataset": f"{src['dataset']}-rig-{name}",
            "sequence": src["sequence"],
            "T_eval_from_dataset": src["T_eval_from_dataset"],
            "frames": frames,
            "source": {"mesh": str(a.mesh), "manifest": str(a.manifest), "rig": rig, "personHeightM": PERSON_HEIGHT_M if name == "person" else None},
        }
        (d / "manifest.json").write_text(json.dumps(m, indent=1) + "\n")
        print(f"{d}: {len(frames)} frames")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
