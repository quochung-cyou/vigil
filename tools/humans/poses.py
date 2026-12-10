"""
Pose library for the Vigil humans (pure data; tools/humans/posing.py applies it in Blender).

One clip per simulator person state (web/src/data/contract PersonState),
authored anatomically so it does not depend on the rig's rest pose:

  ("aim", frame, (left, fwd, up))   point the segment along a direction given
                                    in the body frame of `frame` (a bone, or
                                    "Root" for the whole-body frame)
  ("bend", deg, frame, (l, f, u))   rotate the segment so its tip moves `deg`
                                    toward that body direction (knee, elbow,
                                    spine, wrist, head)
  ("twist", deg)                    rotate about the segment's own axis
  ("restaim", frame)                point the segment along its rest-pose direction
                                    expressed in `frame` (e.g. a foot kept flat)
  ("palm", frame, (l, f, u))        on a forearm: pronate/supinate (forearm, then
                                    wrist) until the palm faces that direction
  ("rootrot", axis, deg)            rotate the whole body about a world axis
                                    ("x" left, "y" back, "z" up), applied in order
  ("reach", frame, (l, f, u), frac, pole, palm_frame, palm)
                                    on an upper arm: set that arm (two-bone IK)
                                    so its hand rests on the support, its lowest
                                    skin posing.REACH_CLEAR_M above the lowest
                                    point of everything else, the wrist frac ×
                                    the arm's length from the shoulder along
                                    that body direction (taken horizontal), the
                                    elbow toward `pole` (body direction), the
                                    palm toward `palm` in `palm_frame`; after
                                    every other op and the finger curl, so each
                                    body's own arm length and build decide the
                                    angles

Body frame: left = the person's left, fwd = facing direction, up = head-up.
Directions are written for the left side and mirrored for the right.
Lying clips put the head toward the person's "forward", as the simulator's
pose frame does (x forward = toward the head when lying).

Support reference (where z = 0 is in the clip, see INTEGRATION.md):
  "min"   the lowest point of the figure rests on z = 0 (floor, mattress)
  "seat"  the buttocks rest on z = 0 (chair seat, bed edge)

Gait: hip/knee/ankle sagittal angles over the stride follow the normal adult
curves tabulated in Winter, "Biomechanics and Motor Control of Human
Movement" (4th ed., 2009), reduced for elderly gait (smaller hip and knee
excursion, longer stride time) [D for the reduction factors].
"""

import math

FPS = 30

# Normal adult sagittal joint angles (deg) vs % of stride from heel strike:
# hip flexion +, knee flexion +, ankle dorsiflexion + (Winter 2009, approx.).
GAIT_HIP = [(0, 30), (10, 25), (30, 5), (50, -10), (60, -5), (75, 20), (87, 30), (100, 30)]
GAIT_KNEE = [(0, 5), (15, 18), (40, 5), (60, 38), (73, 60), (87, 30), (100, 5)]
GAIT_ANKLE = [(0, 0), (8, -6), (45, 10), (62, -18), (75, -2), (100, 0)]

# Palm directions (left side; mirrored for the right).
MEDIAL = (-1.0, 0.1, 0.0)   # toward the thigh, as when the arm hangs relaxed
DOWN = (0.0, 0.0, -1.0)
BACK = (0.0, -1.0, 0.0)


def interp(table, pct):
    """Periodic smooth interpolation of a (percent, value) table."""
    pct = pct % 100.0
    for (p0, v0), (p1, v1) in zip(table, table[1:]):
        if p0 <= pct <= p1:
            u = (pct - p0) / (p1 - p0) if p1 > p0 else 0.0
            u = u * u * (3 - 2 * u)
            return v0 + (v1 - v0) * u
    return table[-1][1]


def mirror(vec, s):
    left, fwd, up = vec
    return (left if s == "l" else -left, fwd, up)


def merge(*dicts):
    out = {}
    for d in dicts:
        for k, v in d.items():
            out.setdefault(k, []).extend(v)
    return out


TRUNK_PARENT = {"pelvis": "Root", "spine_01": "pelvis", "spine_02": "spine_01", "spine_03": "spine_02",
                "neck_01": "spine_03", "head": "neck_01"}


def trunk(pelvis=0.0, s1=0.0, s2=0.0, s3=0.0, neck=0.0, head=0.0, turn=0.0):
    """Sagittal trunk, each bend relative to its parent segment: + forward, - backward."""
    b = {}
    for bone, deg in (("pelvis", pelvis), ("spine_01", s1), ("spine_02", s2), ("spine_03", s3),
                      ("neck_01", neck), ("head", head)):
        if deg:
            b[bone] = [("bend", abs(deg), TRUNK_PARENT[bone], (0, 1, 0) if deg > 0 else (0, -1, 0))]
    if turn:
        b.setdefault("head", []).append(("twist", turn))
    return b


def arm(s, upper, fore=None, elbow=None, palm=MEDIAL, palm_frame="spine_03", wrist=None,
        upper_frame="spine_03", fore_frame="spine_03"):
    """One arm: upper-arm direction; forearm direction or elbow flexion; palm; wrist bend.

    `wrist` is (deg, (l, f, u)) in the Root frame: the hand's tip moves toward that direction.
    """
    b = {f"upperarm_{s}": [("aim", upper_frame, mirror(upper, s))]}
    fore_ops = []
    if fore is not None:
        fore_ops.append(("aim", fore_frame, mirror(fore, s)))
    if elbow:
        fore_ops.append(("bend", elbow, "spine_03", (0, 1, 0)))
    fore_ops.append(("palm", palm_frame, mirror(palm, s)))
    b[f"lowerarm_{s}"] = fore_ops
    if wrist:
        b[f"hand_{s}"] = [("bend", wrist[0], "Root", mirror(wrist[1], s))]
    return b


def arms(**kw):
    return merge(arm("l", **kw), arm("r", **kw))


def legs_standing(knee=6, spread=0.06):
    b = {}
    for s in "lr":
        b[f"thigh_{s}"] = [("aim", "pelvis", mirror((spread, 0.02, -1.0), s))]
        b[f"calf_{s}"] = [("bend", knee, "pelvis", (0, -1, 0))]
        b[f"foot_{s}"] = [("restaim", "Root")]
    return b


def static_pose(bones, curl=0.35, thumb=0.25, root=(), reference="min"):
    return {"frames": 1, "loop": False, "reference": reference, "root": list(root),
            "bones": bones, "curl": curl, "thumb": thumb}


ELDER_TRUNK = trunk(s1=3, s2=4, s3=7, neck=6, head=-12)
UPRIGHT_TRUNK = trunk(s1=1, s2=1, s3=2, neck=2, head=-3)
LYING = [("rootrot", "x", -90.0), ("rootrot", "z", 180.0)]
def hanging(elbow_deg, spread=0.13, swing_deg=0.0):
    """A relaxed arm in the chest frame: upper arm `swing_deg` forward of vertical,
    forearm a further `elbow_deg`, palm toward the thigh."""
    up = math.radians(swing_deg)
    fa = math.radians(swing_deg + elbow_deg)
    return dict(upper=(spread, math.sin(up) + 0.04, -math.cos(up)),
                fore=(spread * 0.7, math.sin(fa), -math.cos(fa)), palm=MEDIAL)


def standing(elder=True):
    a = hanging(15 if elder else 9)
    return static_pose(merge(ELDER_TRUNK if elder else UPRIGHT_TRUNK, legs_standing(), arms(**a)))


def seated_legs(thigh, calf):
    b = {}
    for s in "lr":
        b[f"thigh_{s}"] = [("aim", "Root", mirror(thigh, s))]
        b[f"calf_{s}"] = [("aim", "Root", mirror(calf, s))]
        b[f"foot_{s}"] = [("restaim", "Root")]
    return b


def sitting_on_bed_edge():
    # Hands braced on the mattress beside the hips, fingers forward, palms down.
    b = merge(trunk(pelvis=-6, s1=5, s2=5, s3=7, neck=6, head=-10),
              seated_legs((0.13, 1.0, -0.06), (0.03, 0.10, -1.0)),
              arms(upper=(0.30, -0.10, -1.0), elbow=8, palm=BACK, wrist=(75, (0, 1, 0))))
    return static_pose(b, curl=0.15, thumb=0.12, reference="seat")


def sitting_in_chair():
    # Forearms resting on the thighs, hands on the lap, palms down.
    b = merge(trunk(pelvis=-10, s1=3, s2=3, s3=4, neck=7, head=-9),
              seated_legs((0.12, 1.0, 0.04), (0.03, 0.18, -1.0)),
              arms(upper=(0.14, 0.18, -1.0), fore=(-0.25, 1.0, -0.12), fore_frame="Root",
                   palm=DOWN, palm_frame="Root", wrist=(8, (0, 0, -1))))
    return static_pose(b, curl=0.45, thumb=0.3, reference="seat")


def sitting_in_bed():
    """Long sit against pillows: trunk reclined, legs out on the mattress, hands on the blanket."""
    b = merge(trunk(pelvis=-28, s1=4, s2=4, s3=6, neck=10, head=-6))
    for s in "lr":
        b[f"thigh_{s}"] = [("aim", "Root", mirror((0.07, 1.0, 0.05), s))]
        b[f"calf_{s}"] = [("aim", "Root", mirror((0.03, 1.0, -0.06), s))]
        b[f"foot_{s}"] = [("aim", "Root", mirror((0.12, 0.35, 1.0), s))]
    b = merge(b, arms(upper=(0.18, 0.22, -1.0), fore=(-0.15, 1.0, -0.22), fore_frame="Root",
                      palm=DOWN, palm_frame="Root"))
    return static_pose(b, curl=0.4, thumb=0.3)


def lying_in_bed():
    """Supine on the mattress, head on a pillow, left hand resting on the abdomen."""
    b = merge(trunk(neck=16, head=4))
    for s in "lr":
        b[f"thigh_{s}"] = [("aim", "pelvis", mirror((0.07, 0.04, -1.0), s)), ("twist", -14 if s == "l" else 14)]
        b[f"calf_{s}"] = [("bend", 8, "pelvis", (0, -1, 0))]
        b[f"foot_{s}"] = [("aim", "pelvis", mirror((0.25, 0.55, -1.0), s))]
    # In the lying frame "back" (-fwd) points into the mattress.
    b = merge(b, arm("r", upper=(0.20, 0.03, -1.0), fore=(0.16, 0.20, -1.0), palm=BACK, palm_frame="Root"),
              arm("l", upper=(0.18, 0.12, -1.0), fore=(-0.85, 0.35, 0.15), palm=BACK, palm_frame="Root"))
    return static_pose(b, curl=0.45, thumb=0.3, root=LYING)


def lying_on_floor():
    """After a fall: on the left side, hips and knees bent, the lower arm outstretched."""
    root = LYING + [("rootrot", "y", -78.0)]
    b = merge(trunk(s1=6, s2=6, s3=6, neck=4, head=-6))
    b["thigh_l"] = [("aim", "pelvis", (0.0, 0.55, -1.0))]
    b["calf_l"] = [("bend", 55, "pelvis", (0, -1, 0))]
    b["thigh_r"] = [("aim", "pelvis", (-0.05, 0.85, -0.9))]
    b["calf_r"] = [("bend", 70, "pelvis", (0, -1, 0))]
    for s in "lr":
        b[f"foot_{s}"] = [("aim", "pelvis", mirror((0.10, 0.15, -1.0), s))]
    # The floor is on the person's left: palms toward it.
    to_floor = (1.0, 0.0, 0.0)
    b = merge(b, {"upperarm_l": [("aim", "spine_03", (0.25, 0.35, 1.0))],
                  "lowerarm_l": [("bend", 18, "spine_03", (0, 1, 0)), ("palm", "Root", to_floor)],
                  "upperarm_r": [("aim", "spine_03", (-0.15, 0.95, -0.35))],
                  "lowerarm_r": [("bend", 45, "spine_03", (0, 0, -1)), ("palm", "Root", to_floor)]})
    return static_pose(b, curl=0.35, thumb=0.25, root=root)


def lying_on_side(s):
    """Asleep in bed on side `s` ("l" left, "r" right): lateral decubitus.

    The trunk is rolled 85 deg about its long axis onto that side (not quite
    90: the upper shoulder falls slightly forward), hips flexed about 45 deg
    and knees about 70 deg with the upper leg a little further forward and
    its knee resting on the lower leg, the lower forearm toward the face
    (the hand by the pillow) and the upper arm draped forward onto the
    mattress in front of the chest. This is the semi-flexed side posture
    most sleepers take (VITALS' drawn sleep poses, De Koninck et al. 1992);
    the joint angles are [D]. The figure rests on its lower shoulder, flank,
    hip and leg (tests/assets.rs every_lying_clip_rests_on_the_mattress),
    and the arms lie in front, so the upper flank is free (the rib cage's
    lateral breathing motion is not covered).
    """
    up = "r" if s == "l" else "l"
    # rootrot "y" is the long axis after LYING; negative rolls onto the left.
    root = LYING + [("rootrot", "y", -85.0 if s == "l" else 85.0)]
    b = merge(trunk(s1=8, s2=6, s3=6, neck=10, head=2))
    b[f"thigh_{s}"] = [("aim", "pelvis", mirror((0.02, 0.95, -1.0), s))]
    b[f"calf_{s}"] = [("bend", 70, "pelvis", (0, -1, 0))]
    # The upper thigh adducted toward the mattress so its knee rests on the
    # lower leg; a level upper leg would float a hand's breadth above it.
    b[f"thigh_{up}"] = [("aim", "pelvis", mirror((-0.40, 1.15, -0.9), up))]
    b[f"calf_{up}"] = [("bend", 78, "pelvis", (0, -1, 0))]
    for leg in "lr":
        b[f"foot_{leg}"] = [("aim", "pelvis", mirror((0.10, 0.25, -1.0), leg))]
    # The mattress is on the person's side s ("left" of side s points into it):
    # palms toward it. The lower upper arm lies forward on the mattress, its
    # forearm toward the face and a little up (the hand by the pillow, not
    # under the body). The upper arm drapes forward and down (the aims: a
    # start in front of the chest) and then reaches the mattress: its hand
    # rests on it in front of the chest, the wrist 0.45 of the arm's length
    # ahead of the shoulder and a little toward the feet, the elbow bent
    # forward and up, set per body (a fixed set of angles leaves a short arm's
    # hand in the air and props a long-armed body up on it) [D].
    to_bed = mirror((1.0, 0.0, 0.0), s)
    b = merge(b, {f"upperarm_{s}": [("aim", "spine_03", mirror((0.05, 1.0, 0.15), s))],
                  f"lowerarm_{s}": [("aim", "spine_03", mirror((-0.15, 0.30, 1.0), s)), ("palm", "Root", to_bed)],
                  f"upperarm_{up}": [("aim", "spine_03", mirror((-0.64, 0.76, -0.10), up)),
                                     ("reach", "spine_03", mirror((0.0, 1.0, -0.25), up), 0.45,
                                      mirror((0.3, 1.0, 0.0), up), "Root", to_bed)],
                  f"lowerarm_{up}": [("aim", "spine_03", mirror((-0.45, 0.76, -0.15), up)), ("palm", "Root", to_bed)]})
    return static_pose(b, curl=0.45, thumb=0.3, root=root)


def lying_prone():
    """Asleep in bed face down, the head turned to the right to breathe, arms
    along the body, the left hip a little more abducted ([D] angles). The
    thighs taper, so lying flat the femurs slope down into the mattress from
    hip to knee (about 10 deg: pelvis, knees and toes all on the mattress;
    19 deg props the pelvis up on the knees) and the shanks lie level; no
    foot is held up in the air."""
    root = LYING + [("rootrot", "y", 180.0)]
    b = merge(trunk(neck=4, head=0, turn=70))
    b["thigh_l"] = [("aim", "pelvis", (0.14, 0.18, -1.0))]
    b["thigh_r"] = [("aim", "pelvis", (-0.06, 0.18, -1.0))]
    for leg in "lr":
        b[f"calf_{leg}"] = [("aim", "pelvis", mirror((0.04, 0.02, -1.0), leg))]
        # Plantar flexed down the bed, the toes on the mattress ("fwd" points into it).
        b[f"foot_{leg}"] = [("aim", "pelvis", mirror((0.10, 0.30, -1.0), leg))]
    # In the prone frame "fwd" points into the mattress: the upper arms slope
    # down from the shoulders and the forearms on down to it; palms up, away from it.
    b = merge(b, arm("l", upper=(0.20, 0.50, -1.0), fore=(0.16, 0.20, -1.0), palm=BACK, palm_frame="Root"),
              arm("r", upper=(0.20, 0.50, -1.0), fore=(0.16, 0.20, -1.0), palm=BACK, palm_frame="Root"))
    return static_pose(b, curl=0.45, thumb=0.3, root=root)


def sitting_on_floor():
    """On the floor after a fall, legs out, propped on both hands behind, fingers back."""
    b = merge(trunk(pelvis=-14, s1=9, s2=8, s3=8, neck=8, head=-14))
    for s in "lr":
        b[f"thigh_{s}"] = [("aim", "Root", mirror((0.16, 1.0, 0.10), s))]
        b[f"calf_{s}"] = [("aim", "Root", mirror((0.06, 1.0, -0.32), s))]
        b[f"foot_{s}"] = [("aim", "Root", mirror((0.20, 0.45, 1.0), s))]
    b = merge(b, arms(upper=(0.28, -0.42, -1.0), upper_frame="Root", elbow=4,
                      palm=DOWN, palm_frame="Root", wrist=(70, (0, -1, 0))))
    return static_pose(b, curl=0.15, thumb=0.1)


def kneeling():
    b = merge(trunk(s1=3, s2=3, s3=4, neck=6, head=-8))
    for s in "lr":
        b[f"thigh_{s}"] = [("aim", "Root", mirror((0.10, 0.18, -1.0), s))]
        b[f"calf_{s}"] = [("aim", "Root", mirror((0.03, -1.0, -0.05), s))]
        b[f"foot_{s}"] = [("aim", "Root", mirror((0.05, -1.0, 0.25), s))]
    b = merge(b, arms(**hanging(22, spread=0.14, swing_deg=8)))
    return static_pose(b, curl=0.35, thumb=0.25)


def kneel_to_help():
    """Care worker down on the left knee beside a resident, reaching forward and down."""
    b = merge(trunk(s1=8, s2=8, s3=8, neck=10, head=6))
    b["thigh_l"] = [("aim", "Root", (0.10, 0.10, -1.0))]
    b["calf_l"] = [("aim", "Root", (0.02, -1.0, -0.04))]
    b["foot_l"] = [("aim", "Root", (0.05, -1.0, 0.30))]
    b["thigh_r"] = [("aim", "Root", (-0.16, 1.0, -0.06))]
    b["calf_r"] = [("aim", "Root", (-0.02, 0.10, -1.0))]
    b["foot_r"] = [("restaim", "Root")]
    b = merge(b, arms(upper=(0.18, 0.85, -0.65), elbow=28, palm=DOWN, palm_frame="Root",
                      wrist=(15, (0, 0, -1))))
    return static_pose(b, curl=0.3, thumb=0.25)


def walk_cycle(frames, hip_k, knee_k, ankle_k, arm_swing, elder=True, aid=False):
    """In-place stride cycle; frame f is at stride percent 100*f/frames (last == first)."""
    keys = []
    for f in range(frames + 1):
        pct = 100.0 * f / frames
        if aid:
            b = trunk(s1=5, s2=5, s3=6, neck=7, head=-16)
        else:
            b = trunk(s1=4, s2=4, s3=6 if elder else 2, neck=6 if elder else 2, head=-12 if elder else -3)
        for s, off in (("l", 0.0), ("r", 50.0)):
            hip = interp(GAIT_HIP, pct + off) * hip_k
            knee = interp(GAIT_KNEE, pct + off) * knee_k
            ankle = interp(GAIT_ANKLE, pct + off) * ankle_k
            b[f"thigh_{s}"] = [("aim", "pelvis", mirror((0.05, 0.0, -1.0), s)),
                               ("bend", abs(hip), "pelvis", (0, 1, 0) if hip > 0 else (0, -1, 0))]
            b[f"calf_{s}"] = [("bend", knee, "pelvis", (0, -1, 0))]
            # Ankle relative to the shank: dorsiflexion moves the toes toward the knee.
            b[f"foot_{s}"] = [("bend", abs(ankle), f"calf_{s}", (0, 0, 1) if ankle > 0 else (0, 0, -1))]
            if aid:
                # Both hands on the walking-aid handles: forearms forward and level, palms down.
                b = merge(b, arm(s, upper=(0.20, 0.55, -0.80), fore=(0.02, 1.0, -0.25), fore_frame="Root",
                                 palm=DOWN, palm_frame="Root", wrist=(12, (0, 0, -1))))
            else:
                # Arm swing opposite to the same-side hip; the elbow flexes more on the forward swing.
                swing = -interp(GAIT_HIP, pct + off) * arm_swing
                b = merge(b, arm(s, **hanging(16 + max(0.0, swing) * 0.6, spread=0.12, swing_deg=swing)))
        keys.append(b)
    return {"frames": frames, "loop": True, "reference": "min", "root": [], "keys": keys,
            "curl": 0.75 if aid else 0.35, "thumb": 0.6 if aid else 0.25}


def clips():
    """Every clip by name (simulator states, plus staff variants)."""
    return {
        "Standing": standing(elder=True),
        "StandingUpright": standing(elder=False),
        "SittingOnBedEdge": sitting_on_bed_edge(),
        "SittingInChair": sitting_in_chair(),
        "SittingInBed": sitting_in_bed(),
        "LyingInBed": lying_in_bed(),
        "LyingLeft": lying_on_side("l"),
        "LyingRight": lying_on_side("r"),
        "LyingProne": lying_prone(),
        "LyingOnFloor": lying_on_floor(),
        "SittingOnFloor": sitting_on_floor(),
        "Kneeling": kneeling(),
        "KneelToHelp": kneel_to_help(),
        # Elderly gait: ~1.3 s stride, reduced hip/knee excursion.
        "Walking": walk_cycle(39, 0.85, 0.85, 0.8, 0.30, elder=True),
        # Rollator gait: slower (~1.5 s), shorter steps, hands fixed on the handles.
        "WalkingWithAid": walk_cycle(45, 0.70, 0.80, 0.7, 0.0, elder=True, aid=True),
        # Staff gait: normal adult (~1.1 s stride).
        "WalkingBrisk": walk_cycle(33, 1.0, 1.0, 1.0, 0.45, elder=False),
    }


# Simulator states that reuse another clip.
ALIASES = {"SittingInWheelchair": "SittingInChair"}

REQUIRED = ["LyingInBed", "SittingOnBedEdge", "Standing", "Walking", "WalkingWithAid", "SittingInChair",
            "SittingOnFloor", "LyingOnFloor", "KneelToHelp"]
