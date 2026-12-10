"""
Apply tools/humans/poses.py clips to an MPFB "game_engine" armature and key them.

Rest pose: the figure stands at the origin facing -Y (Blender), so the body
axes at rest are left = +X, forward = -Y, up = +Z. A bone's body frame is
its rest frame carried along by the rotation it has accumulated in the pose
(its own and its parents'), so "forward in the pelvis frame" follows the
pelvis when the trunk tilts or the whole body lies down.
"""
import math

import bpy
import numpy as np
from mathutils import Matrix, Vector

LEFT, FWD, UP = Vector((1, 0, 0)), Vector((0, -1, 0)), Vector((0, 0, 1))
WORLD_AXES = {"x": Vector((1, 0, 0)), "y": Vector((0, 1, 0)), "z": Vector((0, 0, 1))}
FINGERS = ("index", "middle", "ring", "pinky")
# Curl per phalanx (deg at curl = 1) and per finger (pinky curls most).
PHALANX_DEG = (32.0, 42.0, 30.0)
FINGER_GAIN = {"index": 0.8, "middle": 1.0, "ring": 1.1, "pinky": 1.2}
THUMB_DEG = (14.0, 22.0, 26.0)
# Stance phase as a fraction of the stride (toe-off at ~60 % in the gait tables
# of tools/humans/poses.py, Winter 2009).
STANCE_FRACTION = 0.60


def body_vec(v):
    left, fwd, up = v
    return (LEFT * left + FWD * fwd + UP * up).normalized()


def update():
    bpy.context.view_layer.update()


def frame_rot(arm, name):
    """Rotation of bone `name` relative to its rest orientation (armature space)."""
    pb = arm.pose.bones[name]
    rest = arm.data.bones[name].matrix_local.to_3x3().normalized()
    return pb.matrix.to_3x3().normalized() @ rest.inverted()


def bone_dir(pb):
    return (pb.tail - pb.head).normalized()


def rest_dir(arm, name):
    b = arm.data.bones[name]
    return (b.tail_local - b.head_local).normalized()


def rotate_about_head(pb, rot3):
    m = pb.matrix.copy()
    h = m.translation.copy()
    pb.matrix = Matrix.Translation(h) @ rot3.to_4x4() @ Matrix.Translation(-h) @ m
    update()


def rotate_toward(pb, target):
    q = bone_dir(pb).rotation_difference(target.normalized())
    rotate_about_head(pb, q.to_matrix())


# Share of a palm turn taken by the forearm; the wrist takes the rest. The rig has no
# twist bones, so splitting the turn keeps either joint from wringing its skin.
PALM_FOREARM_SHARE = 0.65


def turn_palm(arm, name, target, signs):
    """Rotate the forearm, then the hand, about their own axes until the palm faces `target`."""
    s = name[-1]
    for bone, share in ((name, PALM_FOREARM_SHARE), (f"hand_{s}", 1.0)):
        pb = arm.pose.bones[bone]
        a = bone_dir(pb)
        n = palm_normal(arm, s, signs[s])
        n_p = n - a * n.dot(a)
        t_p = target - a * target.dot(a)
        if n_p.length < 1e-6 or t_p.length < 1e-6:
            continue
        n_p.normalize()
        t_p.normalize()
        ang = math.atan2(a.dot(n_p.cross(t_p)), n_p.dot(t_p))
        rotate_about_head(pb, Matrix.Rotation(ang * share, 3, a))


def apply_op(arm, name, op, signs=None):
    pb = arm.pose.bones[name]
    kind = op[0]
    if kind == "palm":
        turn_palm(arm, name, frame_rot(arm, op[1]) @ body_vec(op[2]), signs)
        return
    if kind == "aim":
        rotate_toward(pb, frame_rot(arm, op[1]) @ body_vec(op[2]))
    elif kind == "restaim":
        rotate_toward(pb, frame_rot(arm, op[1]) @ rest_dir(arm, name))
    elif kind == "bend":
        deg, frame, v = op[1], op[2], op[3]
        if abs(deg) < 1e-6:
            return
        toward = frame_rot(arm, frame) @ body_vec(v)
        axis = bone_dir(pb).cross(toward)
        if axis.length < 1e-6:
            return
        rotate_about_head(pb, Matrix.Rotation(math.radians(deg), 3, axis.normalized()))
    elif kind == "twist":
        rotate_about_head(pb, Matrix.Rotation(math.radians(op[1]), 3, bone_dir(pb)))
    else:
        raise ValueError(f"unknown pose op {op!r}")


def hierarchy(arm):
    order = []
    stack = [b for b in arm.data.bones if b.parent is None]
    while stack:
        b = stack.pop(0)
        order.append(b.name)
        stack.extend(b.children)
    return order


def reset_pose(arm):
    for pb in arm.pose.bones:
        pb.rotation_mode = "QUATERNION"
        pb.matrix_basis = Matrix.Identity(4)
    update()


def palm_signs(arm, body, report=False):
    """+1/-1 per side so that cross(hand axis, index->pinky) points out of the palm.

    Decided by the rest pose's finger curl: MakeHuman's relaxed rest hand
    curls the fingers toward the palm, so the middle finger's tip direction
    turns toward the palm side. `report` prints the cross-checks too: the
    opposed thumb tip and the hand skin's centroid (thicker palm pad) lie on
    the same side; the thumb base sits in the knuckle plane (not usable).
    """
    signs = {}
    co = np.empty(len(body.data.vertices) * 3, dtype=np.float32)
    body.data.vertices.foreach_get("co", co)
    co = co.reshape(-1, 3)
    bones = arm.data.bones
    for s in "lr":
        a = (bones[f"middle_01_{s}"].head_local - bones[f"hand_{s}"].head_local).normalized()
        across = (bones[f"index_01_{s}"].head_local - bones[f"pinky_01_{s}"].head_local).normalized()
        n = a.cross(across).normalized()
        knuckles = (bones[f"index_01_{s}"].head_local + bones[f"pinky_01_{s}"].head_local) / 2
        thumb = (bones[f"thumb_01_{s}"].head_local - knuckles).dot(n)
        d1 = (bones[f"middle_01_{s}"].tail_local - bones[f"middle_01_{s}"].head_local).normalized()
        d3 = (bones[f"middle_03_{s}"].tail_local - bones[f"middle_03_{s}"].head_local).normalized()
        curl = (d3 - d1).dot(n)
        if abs(curl) < 0.02:
            raise RuntimeError(f"hand {s}: rest fingers too straight to tell the palm side (curl {curl:+.3f})")
        signs[s] = 1.0 if curl > 0 else -1.0
        if report:
            g = body.vertex_groups.get(f"hand_{s}")
            idx = [v.index for v in body.data.vertices if g and any(e.group == g.index and e.weight > 0.6 for e in v.groups)]
            mid = (bones[f"hand_{s}"].head_local + bones[f"middle_01_{s}"].head_local) / 2
            skin = (Vector(co[idx].mean(axis=0)) - mid).dot(n) if idx else float("nan")
            tip = (bones[f"thumb_03_{s}"].tail_local - knuckles).dot(n)
            print(f"palm {s}: thumb base {thumb:+.4f} m, thumb tip {tip:+.4f} m, middle-finger curl {curl:+.3f}, "
                  f"skin centroid {skin:+.4f} m ({len(idx)} verts) -> sign {signs[s]:+.0f}")
    return signs


def palm_normal(arm, s, sign):
    p = arm.pose.bones
    a = (p[f"middle_01_{s}"].head - p[f"hand_{s}"].head).normalized()
    across = (p[f"index_01_{s}"].head - p[f"pinky_01_{s}"].head).normalized()
    return (a.cross(across) * sign).normalized()


def curl_hands(arm, curl, thumb, signs):
    for s in "lr":
        for finger in FINGERS:
            for i, deg in enumerate(PHALANX_DEG, start=1):
                pb = arm.pose.bones[f"{finger}_0{i}_{s}"]
                n = palm_normal(arm, s, signs[s])
                axis = bone_dir(pb).cross(n)
                if axis.length > 1e-6:
                    rotate_about_head(pb, Matrix.Rotation(math.radians(deg * curl * FINGER_GAIN[finger]), 3, axis.normalized()))
        for i, deg in enumerate(THUMB_DEG, start=1):
            pb = arm.pose.bones[f"thumb_0{i}_{s}"]
            n = palm_normal(arm, s, signs[s])
            axis = bone_dir(pb).cross(n)
            if axis.length > 1e-6:
                rotate_about_head(pb, Matrix.Rotation(math.radians(deg * thumb), 3, axis.normalized()))


def world_vertices(meshes):
    deps = bpy.context.evaluated_depsgraph_get()
    out = []
    for o in meshes:
        ev = o.evaluated_get(deps)
        me = ev.to_mesh()
        co = np.empty(len(me.vertices) * 3, dtype=np.float32)
        me.vertices.foreach_get("co", co)
        co = co.reshape(-1, 3)
        mw = np.array(o.matrix_world, dtype=np.float32)
        out.append(co @ mw[:3, :3].T + mw[:3, 3])
        ev.to_mesh_clear()
    return np.concatenate(out)


# Seat contact: the buttocks, i.e. the surface (trousers over the hidden
# skin) behind the pelvis, within this half-width of its centre line and
# this depth behind it. The region in front of the pelvis is left out: a
# drop-crotch drapes between the thighs below the seat line, and the hands
# rest on the seat beside the hips [D].
SEAT_HALF_WIDTH_M = 0.15
SEAT_DEPTH_BEHIND_M = 0.20


def place(arm, meshes, reference):
    """Pelvis over the origin; the support contact on z = 0."""
    pelvis = arm.matrix_world @ arm.pose.bones["pelvis"].head
    if reference == "seat":
        v = world_vertices(meshes)
        # The figure faces -Y here (gltf_vec), so behind is +Y.
        behind = v[:, 1] - pelvis.y
        m = (np.abs(v[:, 0] - pelvis.x) < SEAT_HALF_WIDTH_M) & (behind > 0.0) & (behind < SEAT_DEPTH_BEHIND_M) & (v[:, 2] < pelvis.z)
        if not m.any():
            raise RuntimeError("seat placement: no surface behind and below the pelvis")
        z0 = float(v[m, 2].min())
    else:
        v = world_vertices(meshes)
        z0 = float(v[:, 2].min())
    shift = Vector((-pelvis.x, -pelvis.y, -z0))
    root = arm.pose.bones["Root"]
    root.matrix = Matrix.Translation(shift) @ root.matrix
    update()


# A reaching hand's lowest skin rests this far above the support [D]: on it,
# without the hand being what the body is lowered onto.
REACH_CLEAR_M = 0.005
# Height corrections of the wrist target before the hand must have settled
# within REACH_TOL_M (the hand's lowest point moves with the wrist nearly 1:1).
REACH_ITERATIONS = 8
REACH_TOL_M = 0.0005


def dominant_bones(arm, meshes):
    """Per vertex, in world_vertices order, the bone with the largest skin weight ("" if none).

    Read from the evaluated meshes, as world_vertices is: MPFB hides the skin
    under clothes with mask modifiers, so the evaluated mesh has fewer
    vertices than the mesh data (the mask keeps the weights). Only the
    armature's bones count: MPFB's helper groups ("Left", "Right", "Mid",
    a garment's "tucked") weigh 1 and are not skin weights."""
    bones = set(arm.data.bones.keys())
    deps = bpy.context.evaluated_depsgraph_get()
    names = []
    for o in meshes:
        groups = {g.index: g.name for g in o.vertex_groups if g.name in bones}
        ev = o.evaluated_get(deps)
        me = ev.to_mesh()
        for v in me.vertices:
            best = max((g for g in v.groups if g.group in groups), key=lambda g: g.weight, default=None)
            names.append(groups.get(best.group, "") if best is not None else "")
        ev.to_mesh_clear()
    names = np.array(names)
    weighted = float((names != "").mean()) if len(names) else 0.0
    if weighted < 0.9:
        raise RuntimeError(f"reach: only {weighted:.0%} of the evaluated vertices carry skin weights")
    return names


def arm_bones(s):
    """Every bone of one arm, shoulder joint down (side "l" or "r")."""
    digits = [f"{f}_0{i}_{s}" for f in FINGERS + ("thumb",) for i in (1, 2, 3)]
    return {f"upperarm_{s}", f"lowerarm_{s}", f"hand_{s}", *digits}


def solve_two_bone(arm, upper, lower, wrist, pole):
    """Point the upper arm and forearm so the forearm's tail lands on `wrist`
    (world), the elbow bent toward `pole` (world direction); out of reach,
    the arm points straight at it."""
    mw = arm.matrix_world
    to_arm = mw.inverted_safe().to_3x3()
    s = mw @ upper.head
    l1 = (mw @ upper.tail - s).length
    l2 = (mw @ lower.tail - mw @ lower.head).length
    to = wrist - s
    d = min(max(to.length, abs(l1 - l2) + 1e-4), l1 + l2 - 1e-4)
    u = to.normalized()
    a = (l1 * l1 - l2 * l2 + d * d) / (2.0 * d)
    h = math.sqrt(max(l1 * l1 - a * a, 0.0))
    p = pole - u * pole.dot(u)
    if p.length < 1e-6:
        raise RuntimeError("reach: the pole lies along the shoulder-to-wrist line")
    elbow = s + u * a + p.normalized() * h
    rotate_toward(upper, (to_arm @ (elbow - s)).normalized())
    rotate_toward(lower, (to_arm @ (wrist - mw @ lower.head)).normalized())


def reach(arm, meshes, name, op, signs, owner):
    """The "reach" op (tools/humans/poses.py) on upper arm `name`."""
    _, frame, direction, frac, pole, palm_frame, palm = op
    s = name[-1]
    upper, lower = arm.pose.bones[f"upperarm_{s}"], arm.pose.bones[f"lowerarm_{s}"]
    mw = arm.matrix_world
    v = world_vertices(meshes)
    if len(v) != len(owner):
        raise RuntimeError(f"reach: {len(v)} posed vertices but {len(owner)} weighted ones")
    limb = np.isin(owner, list(arm_bones(s)))
    hand = np.isin(owner, list(arm_bones(s) - {f"upperarm_{s}", f"lowerarm_{s}"}))
    if not hand.any() or limb.all():
        seen, counts = np.unique(owner, return_counts=True)
        raise RuntimeError(f"reach: no hand or no rest of the body for {name}; dominant bones seen: {dict(zip(seen.tolist(), counts.tolist()))}")
    support = float(v[~limb, 2].min())
    shoulder = mw @ upper.head
    length = (mw @ upper.tail - shoulder).length + (mw @ lower.tail - mw @ lower.head).length
    along = mw.to_3x3() @ (frame_rot(arm, frame) @ body_vec(direction))
    along.z = 0.0
    if along.length < 1e-6:
        raise RuntimeError("reach: the direction is vertical")
    elbow_toward = (mw.to_3x3() @ (frame_rot(arm, frame) @ body_vec(pole))).normalized()
    wrist = shoulder + along.normalized() * (frac * length)
    wrist.z = support + 0.04
    for _ in range(REACH_ITERATIONS):
        solve_two_bone(arm, upper, lower, wrist, elbow_toward)
        turn_palm(arm, f"lowerarm_{s}", frame_rot(arm, palm_frame) @ body_vec(palm), signs)
        low = float(world_vertices(meshes)[hand, 2].min())
        miss = support + REACH_CLEAR_M - low
        if abs(miss) < REACH_TOL_M:
            return
        wrist.z += miss
    raise RuntimeError(f"reach: {name}'s hand did not settle on the support ({miss * 1000:.1f} mm off)")


def pose_frame(arm, meshes, spec, bones, signs):
    reset_pose(arm)
    root = arm.pose.bones["Root"]
    for _, axis, deg in spec["root"]:
        rotate_about_head(root, Matrix.Rotation(math.radians(deg), 3, WORLD_AXES[axis]))
    reaches = []
    for name in hierarchy(arm):
        for op in bones.get(name, []):
            if op[0] == "reach":
                reaches.append((name, op))
            else:
                apply_op(arm, name, op, signs)
    curl_hands(arm, spec["curl"], spec["thumb"], signs)
    if reaches:
        owner = dominant_bones(arm, meshes)
        for name, op in reaches:
            reach(arm, meshes, name, op, signs, owner)
    place(arm, meshes, spec["reference"])


def key_all(arm, frame):
    for pb in arm.pose.bones:
        pb.keyframe_insert("rotation_quaternion", frame=frame, group=pb.name)
        pb.keyframe_insert("location", frame=frame, group=pb.name)


def bake_clip(arm, meshes, name, spec, signs):
    """Key one clip into a new action, stash it on its own NLA track.

    Returns (action, stride_m). For loops: in an in-place cycle the stance
    foot slides back relative to the pelvis by the distance the body covers
    during stance, so stride = (ankle's fore-aft range) / stance fraction;
    0 for static clips.
    """
    ad = arm.animation_data or arm.animation_data_create()
    act = bpy.data.actions.new(name)
    ad.action = act
    keys = spec.get("keys") or [spec["bones"]]
    ankle = []
    for i, bones in enumerate(keys):
        pose_frame(arm, meshes, spec, bones, signs)
        key_all(arm, i + 1)
        ankle.append(-(arm.matrix_world @ arm.pose.bones["foot_l"].head).y)
    ad.action = None
    track = ad.nla_tracks.new()
    track.name = name
    strip = track.strips.new(name, 1, act)
    if hasattr(strip, "action_slot") and len(getattr(act, "slots", [])) > 0:
        strip.action_slot = act.slots[0]
    track.mute = True
    stride = (max(ankle) - min(ankle)) / STANCE_FRACTION if spec.get("loop") else 0.0
    return act, stride


def show_clip(arm, act, frame=1):
    """Make one clip the active action at a frame (previews)."""
    ad = arm.animation_data
    for t in ad.nla_tracks:
        t.mute = True
    ad.action = act
    if hasattr(ad, "action_slot") and len(getattr(act, "slots", [])) > 0:
        ad.action_slot = act.slots[0]
    bpy.context.scene.frame_set(frame)
    update()
