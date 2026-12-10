/**
 * The skeleton overlay as points the GPU skins with the person's bones:
 * a large dot on each tracked joint (the 14 keypoints the room node's
 * camera model finds, plus the pelvis) and a dotted line along each bone.
 *
 * A point on the segment from a bone to its own child is bound rigidly to
 * that bone, so it stays exactly on the straight line between the two
 * joints in every pose. A segment between joints that are not parent and
 * child (neck to shoulder) blends the two bones linearly along its length:
 * exact at both ends. The crown (top of the head) has no bone; it is the
 * head bone's origin raised to the top of the body mesh in the rest pose,
 * bound rigidly to the head.
 *
 * Pure: joint positions in, typed arrays out.
 */

/** Joints the overlay marks: the camera model's 14 keypoints and the pelvis. */
export const SKELETON_JOINTS = [
  'headCentre',
  'neck_01',
  'upperarm_l',
  'upperarm_r',
  'lowerarm_l',
  'lowerarm_r',
  'hand_l',
  'hand_r',
  'thigh_l',
  'thigh_r',
  'calf_l',
  'calf_r',
  'foot_l',
  'foot_r',
  'pelvis',
] as const;

/** Segments drawn as dotted lines, by joint name (bone names of the shared 53-bone rig). */
export const SKELETON_SEGMENTS: readonly (readonly [string, string])[] = [
  ['pelvis', 'spine_01'],
  ['spine_01', 'spine_02'],
  ['spine_02', 'spine_03'],
  ['spine_03', 'neck_01'],
  ['neck_01', 'head'],
  ['head', 'crown'],
  ['neck_01', 'upperarm_l'],
  ['upperarm_l', 'lowerarm_l'],
  ['lowerarm_l', 'hand_l'],
  ['hand_l', 'middle_01_l'],
  ['neck_01', 'upperarm_r'],
  ['upperarm_r', 'lowerarm_r'],
  ['lowerarm_r', 'hand_r'],
  ['hand_r', 'middle_01_r'],
  ['pelvis', 'thigh_l'],
  ['thigh_l', 'calf_l'],
  ['calf_l', 'foot_l'],
  ['foot_l', 'ball_l'],
  ['pelvis', 'thigh_r'],
  ['thigh_r', 'calf_r'],
  ['calf_r', 'foot_r'],
  ['foot_r', 'ball_r'],
];

/** Spacing of the dots along a bone, m [D]: reads as a line at room scale. */
export const BONE_DOT_SPACING_M = 0.014;
/** Dot diameters, m [D]: joints clearly larger than the line dots. */
export const JOINT_DOT_M = 0.045;
export const BONE_DOT_M = 0.016;

/** A joint in the target bind space and the bone it moves with. */
export interface BindJoint {
  position: readonly [number, number, number];
  /** Index of its bone in the target skeleton. */
  bone: number;
  /** Index of the bone's parent in the target skeleton (-1 for the root). */
  parentBone: number;
}

export interface SkeletonSamples {
  count: number;
  position: Float32Array;
  skinIndex: Uint16Array;
  skinWeight: Float32Array;
  /** Dot diameter per point, m. */
  size: Float32Array;
}

/**
 * Bind-space positions of the joints the overlay needs. `joints` maps rig
 * bone names (and 'crown') to their bind joint; 'headCentre' is derived as
 * the midpoint of the head bone's origin and the crown.
 *
 * `unitM` is how many metres one bind-space unit is (bodyPointsBuild's
 * bindUnitM): the packed humans store quantized positions (gltfpack, about
 * 0.1 mm a unit), so the dots are spaced BONE_DOT_SPACING_M apart in metres,
 * not in units (which made about three million dots a figure).
 */
export function skeletonSamples(
  joints: ReadonlyMap<string, BindJoint>,
  unitM = 1,
): SkeletonSamples {
  const head = joints.get('head');
  const crown = joints.get('crown');
  const all = new Map(joints);
  if (head && crown) {
    all.set('headCentre', {
      position: [
        (head.position[0] + crown.position[0]) / 2,
        (head.position[1] + crown.position[1]) / 2,
        (head.position[2] + crown.position[2]) / 2,
      ],
      bone: head.bone,
      parentBone: head.parentBone,
    });
  }
  const positions: number[] = [];
  const indices: number[] = [];
  const weights: number[] = [];
  const sizes: number[] = [];
  const push = (
    x: number,
    y: number,
    z: number,
    a: number,
    b: number,
    wb: number,
    size: number,
  ): void => {
    positions.push(x, y, z);
    indices.push(a, b, 0, 0);
    weights.push(1 - wb, wb, 0, 0);
    sizes.push(size);
  };
  for (const [from, to] of SKELETON_SEGMENTS) {
    const a = all.get(from);
    const b = all.get(to);
    if (!a || !b) continue;
    const length = Math.hypot(
      b.position[0] - a.position[0],
      b.position[1] - a.position[1],
      b.position[2] - a.position[2],
    );
    // Rigid to `a` when `b` is a's own child (or rides on a's bone, as the crown on the head).
    const rigid = b.parentBone === a.bone || b.bone === a.bone;
    const steps = Math.max(1, Math.round((length * unitM) / BONE_DOT_SPACING_M));
    for (let k = 1; k < steps; k += 1) {
      const t = k / steps;
      push(
        a.position[0] + (b.position[0] - a.position[0]) * t,
        a.position[1] + (b.position[1] - a.position[1]) * t,
        a.position[2] + (b.position[2] - a.position[2]) * t,
        a.bone,
        rigid ? a.bone : b.bone,
        rigid ? 0 : t,
        BONE_DOT_M,
      );
    }
  }
  for (const name of SKELETON_JOINTS) {
    const j = all.get(name);
    if (!j) continue;
    push(j.position[0], j.position[1], j.position[2], j.bone, j.bone, 0, JOINT_DOT_M);
  }
  return {
    count: sizes.length,
    position: new Float32Array(positions),
    skinIndex: new Uint16Array(indices),
    skinWeight: new Float32Array(weights),
    size: new Float32Array(sizes),
  };
}
