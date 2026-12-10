"""Yaw-rotated 3-D boxes: the one box shape the O1 ground truth, the product and the baseline share.

A box is {"centre": [x, y], "size": [long, short], "yaw": radians (direction of the long side),
"z": [bottom, top]} in the evaluation frame (floor at z = 0).

- `min_area_rect`: the minimum-area rectangle of points projected on the floor (the rectangle
  has a side collinear with an edge of the convex hull: H. Freeman, R. Shapira, "Determining the
  minimum-area encasing rectangle for an arbitrary closed curve", CACM 18(7), 1975), the
  pre-registered ground-truth footprint.
- `iou3d`: the pre-registered 3-D IoU, footprint polygon intersection times vertical overlap,
  over the union of the two volumes (as VoteNet's box3d_iou for yaw-only boxes).
"""
from __future__ import annotations

import math

import numpy as np
from scipy.spatial import ConvexHull, QhullError


def corners(box: dict) -> np.ndarray:
    """The footprint's corners, counter-clockwise: the box's own "footprint" polygon when it has
    one (ARKitScenes: the convex hull of its 8 corners on the floor), else its rectangle."""
    if box.get("footprint") is not None:
        return np.asarray(box["footprint"], dtype=float)
    (cx, cy), (l, w), a = box["centre"], box["size"], box["yaw"]
    c, s = math.cos(a), math.sin(a)
    local = np.array([[-l / 2, -w / 2], [l / 2, -w / 2], [l / 2, w / 2], [-l / 2, w / 2]])
    return local @ np.array([[c, s], [-s, c]]) + [cx, cy]


def min_area_rect(xy: np.ndarray) -> dict:
    """centre, size [long, short] and yaw (of the long side, in [0, pi)) of the minimum-area
    rectangle around 2-D points."""
    p = np.unique(np.asarray(xy, dtype=float), axis=0)
    if len(p) < 3:
        hull = p
    else:
        try:
            hull = p[ConvexHull(p).vertices]
        except QhullError:  # collinear points: a degenerate rectangle along their line
            hull = p
    if len(hull) == 1:
        return {"centre": hull[0].tolist(), "size": [0.0, 0.0], "yaw": 0.0}
    best = None
    edges = np.roll(hull, -1, axis=0) - hull
    for e in edges:
        n = math.hypot(*e)
        if n == 0:
            continue
        u = e / n
        v = np.array([-u[1], u[0]])
        a, b = hull @ u, hull @ v
        area = (a.max() - a.min()) * (b.max() - b.min())
        if best is None or area < best[0] - 1e-15:
            best = (area, u, v, a.min(), a.max(), b.min(), b.max())
    _, u, v, a0, a1, b0, b1 = best
    centre = u * (a0 + a1) / 2 + v * (b0 + b1) / 2
    la, lb = a1 - a0, b1 - b0
    d = u if la >= lb else v
    yaw = math.atan2(d[1], d[0]) % math.pi
    return {"centre": centre.tolist(), "size": [max(la, lb), min(la, lb)], "yaw": yaw}


def box_of_points(pts: np.ndarray) -> dict:
    """The pre-registered box of a point set: minimum-area floor rectangle, z from lowest to highest."""
    pts = np.asarray(pts, dtype=float)
    b = min_area_rect(pts[:, :2])
    b["z"] = [float(pts[:, 2].min()), float(pts[:, 2].max())]
    return b


def convex_hull_ccw(xy: np.ndarray) -> np.ndarray:
    """The convex hull of 2-D points, counter-clockwise (scipy's Qhull orders 2-D hull vertices so)."""
    p = np.unique(np.asarray(xy, dtype=float), axis=0)
    if len(p) < 3:
        return p
    try:
        h = p[ConvexHull(p).vertices]
    except QhullError:
        return p
    x, y = h[:, 0], h[:, 1]
    if float(np.dot(x, np.roll(y, -1)) - np.dot(y, np.roll(x, -1))) < 0:
        h = h[::-1]
    return h


def obb_box(corners8: np.ndarray) -> dict:
    """A box from 8 corners in the evaluation frame: the footprint is their convex hull on the
    floor, the vertical extent theirs; centre/size/yaw are the hull's minimum-area rectangle."""
    c = np.asarray(corners8, dtype=float)
    b = min_area_rect(c[:, :2])
    b["footprint"] = convex_hull_ccw(c[:, :2]).tolist()
    b["z"] = [float(c[:, 2].min()), float(c[:, 2].max())]
    return b


def polygon_area(p: np.ndarray) -> float:
    if len(p) < 3:
        return 0.0
    x, y = p[:, 0], p[:, 1]
    return 0.5 * abs(float(np.dot(x, np.roll(y, -1)) - np.dot(y, np.roll(x, -1))))


def clip_convex(subject: np.ndarray, clip: np.ndarray) -> np.ndarray:
    """Sutherland-Hodgman: `subject` clipped by the convex counter-clockwise polygon `clip`."""
    out = [tuple(q) for q in subject]
    n = len(clip)
    for i in range(n):
        a, b = clip[i], clip[(i + 1) % n]
        inp, out = out, []
        if not inp:
            break

        def inside(q):
            return (b[0] - a[0]) * (q[1] - a[1]) - (b[1] - a[1]) * (q[0] - a[0]) >= -1e-12

        def cut(p, q):
            d1 = (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
            d2 = (b[0] - a[0]) * (q[1] - a[1]) - (b[1] - a[1]) * (q[0] - a[0])
            t = d1 / (d1 - d2)
            return (p[0] + t * (q[0] - p[0]), p[1] + t * (q[1] - p[1]))

        for j in range(len(inp)):
            p, q = inp[j - 1], inp[j]
            if inside(q):
                if not inside(p):
                    out.append(cut(p, q))
                out.append(q)
            elif inside(p):
                out.append(cut(p, q))
    return np.array(out, dtype=float).reshape(-1, 2)


def footprint_intersection(a: dict, b: dict) -> float:
    return polygon_area(clip_convex(corners(a), corners(b)))


def iou3d(a: dict, b: dict) -> float:
    """Volume of the intersection over the volume of the union."""
    h = min(a["z"][1], b["z"][1]) - max(a["z"][0], b["z"][0])
    if h <= 0:
        return 0.0
    inter = footprint_intersection(a, b) * h
    va = polygon_area(corners(a)) * (a["z"][1] - a["z"][0])
    vb = polygon_area(corners(b)) * (b["z"][1] - b["z"][0])
    union = va + vb - inter
    return float(inter / union) if union > 0 else 0.0
