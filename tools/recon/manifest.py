"""Frame manifests of the public datasets, for the product and every baseline
(docs/results/recon_eval_preregistration.md, section 3).

    python -I tools/recon/manifest.py DATASET SEQUENCE --data DATA --out MANIFEST.json
    python -I tools/recon/manifest.py list --data DATA

DATASET is one of icl, replica-renders, tum, redwood (as tools/recon/fetch.py
names them, extracted). The manifest (format vigil-recon-frames/1) lists every
frame: its depth image, depth units per metre, colour image, intrinsics
(OpenCV convention: x right, y down, z forward, pixel centres at integer
coordinates) and its camera-to-world pose in the evaluation frame.

The evaluation frame is gravity-aligned with the floor at z = 0 and its
origin under the first frame's camera (as the robot's map frame is its dock):

- up: the normal of the floor, fitted by RANSAC (Open3D segment_plane, 1 cm
  inlier distance) to the ground-truth geometry (TUM, which has none: to its
  depth fused at the ground-truth poses), among the large planes the one
  closest to the cameras' mean image-up direction, oriented so the cameras
  are above it;
- the floor: the lowest large plane perpendicular to up (within 10 degrees),
  holding at least 2 % of the sampled points [D];
- then each frame: T_eval_cam = T_eval_from_dataset @ T_dataset_cam.

Each dataset's camera convention is checked, not assumed: the depth of
evenly spaced frames, back-projected at their ground-truth poses, must lie on
the ground-truth geometry (median distance reported as `poseCheckMedianM`).

ICL-NUIM: its TUM-format poses (livingRoom{k}.gt.freiburg) are not in its
mesh's frame, so the POV-Ray poses of the same sequences are used
(livingRoom{k}n.gt.sim, "Tpov_cam"), whose world is the mesh's. POV-Ray's
camera has y up (codes.html's negative y focal length) and its world is
left-handed: the camera's y axis and then the world's y axis are reflected,
which leaves proper camera rotations in a right-handed evaluation frame.
Even so, the depth at those poses lies a median several centimetres off the
.obj mesh (the pose check says how far, per sequence), which the dataset's
own paper meets by aligning each reconstruction to the model before
measuring (Handa et al., ICRA 2014, sec. VI-B); this evaluation does not
re-align, and reports the check beside every ICL-NUIM score.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import math
import sys
from dataclasses import dataclass
from pathlib import Path

import numpy as np

# This tool's own directory (python -I leaves it off sys.path): its sibling modules.
sys.path.insert(0, str(Path(__file__).resolve().parent))
from meshio import read_mesh  # noqa: E402

FORMAT = "vigil-recon-frames/1"

# Official intrinsics and depth scales, with where they are stated.
TUM_FR2 = (520.9, 521.0, 325.1, 249.7)  # cvg.cit.tum.de .../rgbd-dataset/file_formats ("Freiburg 2")
TUM_DEPTH_SCALE = 5000.0  # file_formats: "The depth images are scaled by a factor of 5000"
TUM_MAX_DT = 0.02  # tools page: associate.py --max_difference default 0.02 s
ICL_K = (481.20, 480.00, 319.50, 239.50)  # VaFRIC/codes.html (its fy is given as -480.00, see above)
ICL_DEPTH_SCALE = 5000.0  # the "TUM RGB-D compatible" PNGs: the TUM scale
REPLICA_K = (600.0, 600.0, 599.5, 339.5)  # cvg/nice-slam configs/Replica/replica.yaml
REPLICA_SIZE = (1200, 680)
REPLICA_DEPTH_SCALE = 6553.5  # replica.yaml png_depth_scale
REDWOOD_K = (525.0, 525.0, 319.5, 239.5)  # redwood-data.org/indoor_lidar_rgbd: focal 525, principal point (319.5, 239.5)
REDWOOD_DEPTH_SCALE = 1000.0  # "pixel values represent depth in millimeters"

# Floor fit [D].
RANSAC_DIST_M = 0.01
PLANE_MIN_SHARE = 0.02
UP_TOLERANCE_DEG = 10.0
POSE_CHECK_FRAMES = 20


@dataclass
class Frame:
    index: int
    t: float
    depth: Path
    depth_scale: float
    rgb: Path | None
    width: int
    height: int
    k: tuple[float, float, float, float]
    T: np.ndarray  # 4x4 camera-to-dataset-world, OpenCV camera axes


def quat_pose(tx, ty, tz, qx, qy, qz, qw) -> np.ndarray:
    q = np.array([qw, qx, qy, qz], float)
    q /= np.linalg.norm(q)
    w, x, y, z = q
    R = np.array(
        [
            [1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w)],
            [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w)],
            [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y)],
        ]
    )
    T = np.eye(4)
    T[:3, :3] = R
    T[:3, 3] = [tx, ty, tz]
    return T


def read_tum_poses(path: Path) -> list[tuple[float, np.ndarray]]:
    out = []
    for line in path.read_text().splitlines():
        s = line.strip()
        if not s or s.startswith("#"):
            continue
        v = [float(x) for x in s.split()]
        out.append((v[0], quat_pose(*v[1:8])))
    return out


def read_tum_list(path: Path) -> list[tuple[float, str]]:
    out = []
    for line in path.read_text().splitlines():
        s = line.strip()
        if s and not s.startswith("#"):
            t, name = s.split()[:2]
            out.append((float(t), name))
    return out


def associate(a: list[float], b: list[float], max_dt: float) -> list[tuple[int, int]]:
    """TUM associate.py's rule: greedy nearest pairs within max_dt, each used once."""
    cand = sorted((abs(ta - tb), i, j) for i, ta in enumerate(a) for j, tb in enumerate(b) if abs(ta - tb) < max_dt) if len(a) * len(b) < 4e6 else None
    if cand is None:  # long sequences: the same rule by a sorted sweep
        cand = []
        bs = np.array(b)
        for i, ta in enumerate(a):
            lo, hi = np.searchsorted(bs, ta - max_dt), np.searchsorted(bs, ta + max_dt)
            cand += [(abs(ta - bs[j]), i, j) for j in range(lo, hi)]
        cand.sort()
    used_a, used_b, pairs = set(), set(), []
    for _, i, j in cand:
        if i not in used_a and j not in used_b:
            used_a.add(i)
            used_b.add(j)
            pairs.append((i, j))
    return sorted(pairs)


FLIP_Y = np.diag([1.0, -1.0, 1.0, 1.0])

def icl_sim_frames(data: Path, seq: str) -> tuple[list[Frame], dict]:
    """ICL-NUIM frames at the POV-Ray poses (livingRoom{k}n.gt.sim, one 3 x 4
    [R | t] per frame, "Tpov_cam", the pose of the camera in POV-Ray's world,
    which is the mesh's). POV-Ray's camera has y up (hence codes.html's
    negative y focal length): the OpenCV camera is that pose with its y axis
    reversed, T_pov_cam @ FLIP_Y, used here with the positive focal length.

    Numbering: image k is gt.freiburg's stamp k (image 0 has no pose: depth
    reprojected between frames agrees best at that offset, 7-10 mm median on
    kt0-kt3, by RECON-RGBDSLAM's check), and gt.sim's block k - 1 is
    gt.freiburg's stamp k (one rigid transform maps every camera centre of one
    onto the other to under 1e-6 m)."""
    k = int(seq.removeprefix("lr_kt"))
    root = data / "icl" / "extracted" / f"living_room_traj{k}n_frei_png"
    sim = data / "icl" / f"livingRoom{k}n.gt.sim"
    rows = [[float(x) for x in l.split()] for l in sim.read_text().splitlines() if l.strip()]
    poses = []
    for b in range(0, len(rows), 3):
        T = np.eye(4)
        T[:3, :] = np.array(rows[b : b + 3])
        poses.append(T)
    frames = []
    for line in (root / "associations.txt").read_text().splitlines():
        p = line.split()
        if len(p) < 4:
            continue
        i = int(p[0])
        if 1 <= i <= len(poses):
            frames.append(Frame(i, i / 30.0, root / p[1], ICL_DEPTH_SCALE, root / p[3], 640, 480, ICL_K, poses[i - 1] @ FLIP_Y))
    return frames, {"gt": str(sim), "frameRate": "30 Hz assumed for t (ICL-NUIM renders frames, not times)"}


def replica_render_frames(data: Path, scene: str) -> tuple[list[Frame], dict]:
    root = data / "replica-renders" / "extracted" / "Replica" / scene
    if not root.exists():
        root = data / "replica-renders" / "extracted" / "Replica" / "Replica" / scene
    lines = [l for l in (root / "traj.txt").read_text().splitlines() if l.strip()]
    frames = []
    for i, line in enumerate(lines):
        T = np.array([float(x) for x in line.split()]).reshape(4, 4)
        frames.append(
            Frame(i, i / 30.0, root / "results" / f"depth{i:06d}.png", REPLICA_DEPTH_SCALE, root / "results" / f"frame{i:06d}.jpg", *REPLICA_SIZE, REPLICA_K, T)
        )
    return frames, {"traj": str(root / "traj.txt"), "frameRate": "30 Hz assumed for t (renders)"}


def tum_frames(data: Path, seq: str) -> tuple[list[Frame], dict]:
    root = data / "tum" / "extracted" / f"rgbd_dataset_freiburg2_{seq}" / f"rgbd_dataset_freiburg2_{seq}"
    if not root.exists():
        root = data / "tum" / "extracted" / f"rgbd_dataset_freiburg2_{seq}"
    depth = read_tum_list(root / "depth.txt")
    rgb = read_tum_list(root / "rgb.txt")
    gt = read_tum_poses(root / "groundtruth.txt")
    d_gt = associate([t for t, _ in depth], [t for t, _ in gt], TUM_MAX_DT)
    d_rgb = dict(associate([t for t, _ in depth], [t for t, _ in rgb], TUM_MAX_DT))
    frames = []
    for i, j in d_gt:
        t, name = depth[i]
        r = d_rgb.get(i)
        frames.append(Frame(len(frames), t, root / name, TUM_DEPTH_SCALE, root / rgb[r][1] if r is not None else None, 640, 480, TUM_FR2, gt[j][1]))
    return frames, {"root": str(root), "associated": f"{len(frames)} of {len(depth)} depth frames within {TUM_MAX_DT} s of a ground-truth pose"}


def axis_angle(v: np.ndarray) -> np.ndarray:
    """Rotation matrix of an axis-angle vector (Rodrigues)."""
    a = float(np.linalg.norm(v))
    if a < 1e-12:
        return np.eye(3)
    k = v / a
    K = np.array([[0, -k[2], k[1]], [k[2], 0, -k[0]], [-k[1], k[0], 0]])
    return np.eye(3) + math.sin(a) * K + (1 - math.cos(a)) * K @ K


def arkit_root(data: Path, video: str) -> Path:
    return data / "arkitscenes" / "extracted" / video / video


def arkit_frames(data: Path, video: str) -> tuple[list[Frame], dict]:
    """ARKitScenes 3DOD frames, read as its official loader reads them
    (threedod/benchmark_scripts/utils/tenFpsDataLoader.py, github.com/apple/ARKitScenes):
    lowres_wide.traj lines are 'timestamp, axis-angle rotation, translation' of
    the world-to-camera transform, inverted into camera-to-world; a frame takes
    the pose of its timestamp (3 decimals), else one within 0.005 s; its
    intrinsics are the .pincam at its timestamp, or 0.001 s either side; depth
    (lowres_depth, millimetres) and colour (lowres_wide) share the timestamp."""
    root = arkit_root(data, video) / f"{video}_frames"
    poses: dict[str, np.ndarray] = {}
    for line in (root / "lowres_wide.traj").read_text().splitlines():
        t = line.split()
        if len(t) != 7:
            continue
        E = np.eye(4)
        E[:3, :3] = axis_angle(np.array([float(x) for x in t[1:4]]))
        E[:3, 3] = [float(x) for x in t[4:7]]
        poses[f"{round(float(t[0]), 3):.3f}"] = np.linalg.inv(E)
    keys = np.array(sorted(float(k) for k in poses))
    frames, missing = [], 0
    for d in sorted((root / "lowres_depth").glob("*.png"), key=lambda p: float(p.stem.split("_")[1])):
        ts = d.stem.split("_")[1]
        T = poses.get(ts)
        if T is None and len(keys):
            j = int(np.argmin(np.abs(keys - float(ts))))
            if abs(keys[j] - float(ts)) < 0.005:
                T = poses[f"{keys[j]:.3f}"]
        pin = None
        for cand in (ts, f"{float(ts) - 0.001:.3f}", f"{float(ts) + 0.001:.3f}"):
            p = root / "lowres_wide_intrinsics" / f"{video}_{cand}.pincam"
            if p.exists():
                pin = [float(x) for x in p.read_text().split()]
                break
        if T is None or pin is None:
            missing += 1
            continue
        w, h, fx, fy, cx, cy = pin
        rgb = root / "lowres_wide" / d.name
        frames.append(Frame(len(frames), float(ts), d, 1000.0, rgb if rgb.exists() else None, int(w), int(h), (fx, fy, cx, cy), T))
    return frames, {"root": str(root), "framesWithoutPoseOrIntrinsics": missing}


def arkit_gravity(data: Path, video: str) -> np.ndarray | None:
    """The world axis every annotated box turns about (the boxes are gravity-aligned),
    from the obbAligned rotations; None when they do not share one."""
    ann = arkit_root(data, video) / f"{video}_3dod_annotation.json"
    if not ann.exists():
        return None
    boxes = json.loads(ann.read_text()).get("data", [])
    axes = []
    for b in boxes:
        R = np.array(b["segments"]["obbAligned"]["normalizedAxes"], float).reshape(3, 3)
        for M in (R, R.T):
            for v in M:
                k = int(np.argmax(np.abs(v)))
                if abs(v[k]) > 0.999:
                    axes.append(k)
    if not axes:
        return None
    k = max(set(axes), key=axes.count)
    up = np.zeros(3)
    up[k] = 1.0
    return up


def read_log_trajectory(path: Path) -> list[np.ndarray]:
    """The Redwood/Open3D .log trajectory: per frame a 'i j n' line then a 4x4."""
    rows = [l.split() for l in path.read_text().splitlines() if l.strip()]
    out = []
    for k in range(0, len(rows), 5):
        out.append(np.array([[float(x) for x in r] for r in rows[k + 1 : k + 5]]))
    return out


def redwood_frames(data: Path, scene: str) -> tuple[list[Frame], dict]:
    ex = data / "redwood" / "extracted"
    seq = next(p for p in sorted((ex / f"{scene}_rgbd").rglob("depth")) if p.is_dir())
    logs = sorted((ex / f"{scene}_poses").rglob("*.log"))
    if len(logs) != 1:
        raise SystemExit(f"redwood {scene}: expected one .log trajectory, found {[str(p) for p in logs]}")
    poses = read_log_trajectory(logs[0])
    depths = sorted(seq.glob("*.png"))
    rgbs = sorted((seq.parent / "image").glob("*.jpg")) or sorted((seq.parent / "image").glob("*.png"))
    if len(poses) != len(depths):
        raise SystemExit(f"redwood {scene}: {len(poses)} poses for {len(depths)} depth images")
    frames = [Frame(i, i / 30.0, d, REDWOOD_DEPTH_SCALE, rgbs[i] if i < len(rgbs) else None, 640, 480, REDWOOD_K, T) for i, (d, T) in enumerate(zip(depths, poses))]
    return frames, {"poses": str(logs[0]), "note": "the authors' estimated poses (no ground-truth trajectory)", "frameRate": "30 Hz"}


# ---- ground-truth geometry ----------------------------------------------------------------


def gt_geometry_path(data: Path, dataset: str, seq: str) -> Path | None:
    if dataset == "icl":
        objs = sorted((data / "icl" / "extracted" / "living_room_obj_mtl").rglob("*.obj"))
        return objs[0] if objs else None
    if dataset == "replica-renders":
        for p in [data / "replica-renders" / "extracted" / "Replica" / f"{seq}_mesh.ply", data / "replica-renders" / "extracted" / "Replica" / "Replica" / f"{seq}_mesh.ply"]:
            if p.exists():
                return p
        return None
    if dataset == "redwood":
        plys = sorted((data / "redwood" / "extracted" / f"{seq}_lidar_resampled").rglob("*.ply"))
        return plys[0] if plys else None
    return None


def depth_points(f: Frame, stride: int = 8, max_depth: float = 3.0) -> np.ndarray:
    """Back-projected depth of one frame in its camera frame (stride-subsampled)."""
    from PIL import Image

    d = np.asarray(Image.open(f.depth)).astype(np.float64) / f.depth_scale
    fx, fy, cx, cy = f.k
    v, u = np.mgrid[0 : d.shape[0] : stride, 0 : d.shape[1] : stride]
    z = d[::stride, ::stride]
    ok = (z > 0) & (z <= max_depth)
    x = (u[ok] - cx) / fx * z[ok]
    y = (v[ok] - cy) / fy * z[ok]
    return np.stack([x, y, z[ok]], 1)


def world_points(frames: list[Frame], n: int, stride: int = 8) -> np.ndarray:
    pick = np.linspace(0, len(frames) - 1, min(n, len(frames))).round().astype(int)
    pts = []
    for i in pick:
        f = frames[i]
        p = depth_points(f, stride)
        pts.append(p @ f.T[:3, :3].T + f.T[:3, 3])
    return np.concatenate(pts) if pts else np.zeros((0, 3))


def load_geometry(path: Path):
    """(points, normals, raycasting scene or None) of a mesh or point cloud."""
    import open3d as o3d

    o3d.utility.random.seed(0)
    mesh = read_mesh(path)
    if len(mesh.triangles) > 0:
        mesh.compute_vertex_normals()
        pcd = mesh.sample_points_uniformly(number_of_points=400_000)
        scene = o3d.t.geometry.RaycastingScene()
        scene.add_triangles(o3d.t.geometry.TriangleMesh.from_legacy(mesh))
        return np.asarray(pcd.points), np.asarray(pcd.normals), scene
    pcd = o3d.io.read_point_cloud(str(path))
    if len(pcd.points) > 2_000_000:
        pcd = pcd.random_down_sample(2_000_000 / len(pcd.points))
    if not pcd.has_normals():
        pcd.estimate_normals(o3d.geometry.KDTreeSearchParamHybrid(radius=0.05, max_nn=30))
    return np.asarray(pcd.points), np.asarray(pcd.normals), None


def distance_to(points_eval: np.ndarray, geom_pts: np.ndarray, scene) -> np.ndarray:
    import open3d as o3d

    if scene is not None:
        return scene.compute_distance(o3d.core.Tensor(points_eval.astype(np.float32))).numpy()
    from scipy.spatial import cKDTree

    return cKDTree(geom_pts).query(points_eval, workers=2)[0]


def pose_check(frames: list[Frame], geom_pts, scene) -> float:
    p = world_points(frames, POSE_CHECK_FRAMES)
    return float(np.median(distance_to(p, geom_pts, scene))) if len(p) else float("nan")


# ---- the floor and the evaluation frame ---------------------------------------------------


def rotation_to_z(up: np.ndarray) -> np.ndarray:
    """The smallest rotation taking unit vector `up` to +z (Rodrigues)."""
    up = up / np.linalg.norm(up)
    z = np.array([0.0, 0.0, 1.0])
    v = np.cross(up, z)
    s, c = np.linalg.norm(v), float(up @ z)
    if s < 1e-12:
        return np.eye(3) if c > 0 else np.diag([1.0, -1.0, -1.0])
    k = v / s
    K = np.array([[0, -k[2], k[1]], [k[2], 0, -k[0]], [-k[1], k[0], 0]])
    a = math.atan2(s, c)
    return np.eye(3) + math.sin(a) * K + (1 - math.cos(a)) * K @ K


def fit_floor(points: np.ndarray, cams: np.ndarray, cam_up: np.ndarray, seed: int = 0) -> dict:
    """The floor plane of `points`: up and offset, as the module docstring says."""
    import open3d as o3d

    o3d.utility.random.seed(seed)
    pcd = o3d.geometry.PointCloud(o3d.utility.Vector3dVector(points))
    rest = pcd
    planes = []
    n_total = len(points)
    for _ in range(8):
        if len(rest.points) < 1000:
            break
        model, inl = rest.segment_plane(RANSAC_DIST_M, 3, 2000)
        if len(inl) < PLANE_MIN_SHARE * n_total:
            break
        a, b, c, d = model
        n = np.array([a, b, c])
        norm = np.linalg.norm(n)
        inl_pts = np.asarray(rest.points)[inl]
        planes.append({"n": n / norm, "d": d / norm, "count": len(inl), "pts": inl_pts})
        rest = rest.select_by_index(inl, invert=True)
    if not planes:
        raise SystemExit("no plane found for the floor fit")
    cam_up = cam_up / np.linalg.norm(cam_up)
    # Up: among the planes, the normal closest to the cameras' image-up (either sign).
    best = max(planes, key=lambda p: abs(p["n"] @ cam_up))
    up = best["n"] * np.sign(best["n"] @ cam_up)
    cos_tol = math.cos(math.radians(UP_TOLERANCE_DEG))
    horizontal = []
    for p in planes:
        if abs(p["n"] @ up) >= cos_tol:
            n = p["n"] * np.sign(p["n"] @ up)
            h = float(np.median(p["pts"] @ up))
            horizontal.append((h, p, n))
    cam_h = float(np.median(cams @ up))
    below = [x for x in horizontal if x[0] < cam_h]
    if not below:
        raise SystemExit("no horizontal plane below the cameras")
    h, p, n = min(below, key=lambda x: x[0])
    # Refine: least-squares plane of that plane's inliers.
    c = p["pts"].mean(0)
    _, _, vt = np.linalg.svd(p["pts"] - c, full_matrices=False)
    n_ls = vt[2] * np.sign(vt[2] @ up)
    resid = (p["pts"] - c) @ n_ls
    return {
        "up": n_ls,
        "floorPoint": c,
        "inliers": int(p["count"]),
        "rmsResidualM": float(np.sqrt(np.mean(resid**2))),
        "angleToCameraUpDeg": float(np.degrees(np.arccos(np.clip(n_ls @ cam_up, -1, 1)))),
        "planesFound": len(planes),
        "cameraHeightMedianM": float(np.median((cams - c) @ n_ls)),
    }


def eval_transform(fit: dict, first_cam: np.ndarray) -> np.ndarray:
    R = rotation_to_z(fit["up"])
    T = np.eye(4)
    T[:3, :3] = R
    T[:3, 3] = -R @ fit["floorPoint"]
    o = T[:3, :3] @ first_cam + T[:3, 3]
    T[0, 3] -= o[0]
    T[1, 3] -= o[1]
    return T


def build(dataset: str, seq: str, data: Path) -> dict:
    notes: dict = {}
    # A reflection of the dataset's world first, where its world is left-handed.
    pre = np.eye(4)
    if dataset == "icl":
        frames, info = icl_sim_frames(data, seq)
        geom_path = gt_geometry_path(data, dataset, seq)
        if geom_path is None:
            raise SystemExit("icl: the living room mesh is not extracted")
        pre = FLIP_Y
        notes["world"] = (
            "POV-Ray's world (the mesh's and the .gt.sim poses') is left-handed (Handa et al., ICRA 2014, sec. II); "
            "T_eval_from_dataset reflects its y axis first, so the evaluation frame is right-handed"
        )
    elif dataset == "replica-renders":
        frames, info = replica_render_frames(data, seq)
        geom_path = gt_geometry_path(data, dataset, seq)
    elif dataset == "tum":
        frames, info = tum_frames(data, seq)
        geom_path = None
    elif dataset == "redwood":
        frames, info = redwood_frames(data, seq)
        geom_path = gt_geometry_path(data, dataset, seq)
    elif dataset == "arkitscenes":
        frames, info = arkit_frames(data, seq)
        geom_path = arkit_root(data, seq) / f"{seq}_3dod_mesh.ply"
        gravity = arkit_gravity(data, seq)
        if gravity is None:
            raise SystemExit(f"arkitscenes/{seq}: the boxes share no vertical axis")
        notes["upPrior"] = f"the annotated boxes' common axis, world axis {int(np.argmax(gravity))}, positive (Amendment 1)"
    else:
        raise SystemExit(f"unknown dataset {dataset}")
    if not frames:
        raise SystemExit(f"{dataset}/{seq}: no frames")
    if geom_path is not None:
        geom_pts, geom_n, scene = load_geometry(geom_path)
        check = pose_check(frames, geom_pts, scene)  # in the dataset's own world
        fit_pts = geom_pts @ pre[:3, :3].T
        floor_source = str(geom_path)
    else:
        check = None
        fit_pts = world_points(frames, 200, stride=4) @ pre[:3, :3].T
        floor_source = "the sequence's depth fused at its ground-truth poses (no ground-truth geometry)"
    for f in frames:
        f.T = pre @ f.T
        if np.linalg.det(f.T[:3, :3]) < 0.99:
            raise SystemExit(f"{dataset}/{seq} frame {f.index}: the camera pose is not a rotation in the evaluation frame")
    cams = np.array([f.T[:3, 3] for f in frames])
    # The prior up: ARKitScenes' gravity axis (its device is held in any
    # orientation), else the cameras' mean image-up (minus their y axis).
    cam_up = gravity if dataset == "arkitscenes" else -np.mean([f.T[:3, 1] for f in frames], 0)
    fit = fit_floor(fit_pts, cams, cam_up)
    E = eval_transform(fit, cams[0])
    T = E @ pre
    out_frames = []
    for f in frames:
        Te = E @ f.T
        out_frames.append(
            {
                "index": f.index,
                "t": f.t,
                "depth": str(f.depth),
                "depth_scale": f.depth_scale,
                "rgb": str(f.rgb) if f.rgb else None,
                "width": f.width,
                "height": f.height,
                "fx": f.k[0],
                "fy": f.k[1],
                "cx": f.k[2],
                "cy": f.k[3],
                "T_eval_cam": [float(x) for x in Te.reshape(-1)],
            }
        )
    return {
        "format": FORMAT,
        "dataset": dataset,
        "sequence": seq,
        "T_eval_from_dataset": [float(x) for x in T.reshape(-1)],
        "frames": out_frames,
        "source": info | notes,
        "groundTruthGeometry": str(geom_path) if geom_path else None,
        "poseCheckMedianM": check,
        "floorFit": {k: (v.tolist() if isinstance(v, np.ndarray) else v) for k, v in fit.items()} | {"source": floor_source},
    }


SEQUENCES = {
    "icl": [f"lr_kt{k}" for k in range(4)],
    "replica-renders": ["room0", "room1", "room2", "office0", "office1", "office2", "office3", "office4"],
    "tum": ["pioneer_360", "pioneer_slam", "pioneer_slam2", "pioneer_slam3"],
    "redwood": ["apartment", "bedroom"],
}


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("dataset", choices=list(SEQUENCES) + ["arkitscenes", "list"])
    ap.add_argument("sequence", nargs="?")
    ap.add_argument("--data", type=Path, required=True)
    ap.add_argument("--out", type=Path)
    a = ap.parse_args(argv)
    if a.dataset == "list":
        for k, v in SEQUENCES.items():
            print(k, " ".join(v))
        return 0
    if a.dataset == "arkitscenes":
        if not (a.sequence or "").isdigit():
            ap.error("arkitscenes: the sequence is a 3DOD video id")
    elif a.sequence not in SEQUENCES[a.dataset]:
        ap.error(f"{a.dataset} sequences: {' '.join(SEQUENCES[a.dataset])}")
    if a.out is None or a.out.exists():
        ap.error("--out MANIFEST.json (a new file)")
    m = build(a.dataset, a.sequence, a.data)
    a.out.parent.mkdir(parents=True, exist_ok=True)
    text = json.dumps(m, indent=1)
    a.out.write_text(text + "\n")
    print(
        f"{a.dataset}/{a.sequence}: {len(m['frames'])} frames; pose check {m['poseCheckMedianM']}; "
        f"floor fit rms {m['floorFit']['rmsResidualM']:.4f} m, camera height median {m['floorFit']['cameraHeightMedianM']:.2f} m; "
        f"sha256 {hashlib.sha256(text.encode()).hexdigest()[:12]}"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
