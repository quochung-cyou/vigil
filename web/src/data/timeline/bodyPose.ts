/**
 * Blending a recorded body (BodyPose, code/crates/vigil-body) between two
 * consecutive frames. Clip layers are matched by clip: times and weights
 * lerp (walk times are recorded unwrapped, so a lerp never runs backwards
 * across a loop), a layer present in one frame only fades with alpha. The
 * heading follows the shortest arc, the breathing excursions lerp, and bone
 * overrides present in both frames slerp; an override in one frame only is
 * kept until halfway (its clip's weight is already near zero there). At
 * the frame times the result is exactly the recorded pose.
 */
import type { BodyPose, BoneRotation, ClipLayer } from '@/data/contract';
import { lerp, lerpAngle } from '@/lib/math';

function slerp4(
  a: readonly number[],
  b: readonly number[],
  t: number,
): [number, number, number, number] {
  let [bx, by, bz, bw] = [b[0] ?? 0, b[1] ?? 0, b[2] ?? 0, b[3] ?? 1];
  const [ax, ay, az, aw] = [a[0] ?? 0, a[1] ?? 0, a[2] ?? 0, a[3] ?? 1];
  let d = ax * bx + ay * by + az * bz + aw * bw;
  if (d < 0) {
    [bx, by, bz, bw] = [-bx, -by, -bz, -bw];
    d = -d;
  }
  let s = 1 - t;
  let u = t;
  if (d < 0.9995) {
    const theta = Math.acos(d);
    const sin = Math.sin(theta);
    s = Math.sin(s * theta) / sin;
    u = Math.sin(u * theta) / sin;
  }
  const q: [number, number, number, number] = [
    ax * s + bx * u,
    ay * s + by * u,
    az * s + bz * u,
    aw * s + bw * u,
  ];
  const n = Math.hypot(...q) || 1;
  return [q[0] / n, q[1] / n, q[2] / n, q[3] / n];
}

export function interpolateBody(
  a: BodyPose | undefined,
  b: BodyPose | undefined,
  alpha: number,
): BodyPose | undefined {
  if (!a || !b || a.character !== b.character) return a;
  const layers: ClipLayer[] = [];
  for (const la of a.layers) {
    const lb = b.layers.find((l) => l.clip === la.clip);
    layers.push(
      lb
        ? {
            clip: la.clip,
            timeS: lerp(la.timeS, lb.timeS, alpha),
            weight: lerp(la.weight, lb.weight, alpha),
          }
        : { clip: la.clip, timeS: la.timeS, weight: la.weight * (1 - alpha) },
    );
  }
  for (const lb of b.layers)
    if (!a.layers.some((l) => l.clip === lb.clip))
      layers.push({ clip: lb.clip, timeS: lb.timeS, weight: lb.weight * alpha });
  const overrides: BoneRotation[] = [];
  const ao = a.overrides ?? [];
  const bo = b.overrides ?? [];
  for (const oa of ao) {
    const ob = bo.find((o) => o.bone === oa.bone);
    if (ob) overrides.push({ bone: oa.bone, rotation: slerp4(oa.rotation, ob.rotation, alpha) });
    else if (alpha < 0.5) overrides.push(oa);
  }
  if (alpha >= 0.5)
    for (const ob of bo) if (!ao.some((o) => o.bone === ob.bone)) overrides.push(ob);
  return {
    character: a.character,
    yawRad: lerpAngle(a.yawRad, b.yawRad, alpha),
    layers,
    overrides,
    breathChestM: lerp(a.breathChestM, b.breathChestM, alpha),
    breathAbdomenM: lerp(a.breathAbdomenM, b.breathAbdomenM, alpha),
    scale: lerp(a.scale, b.scale, alpha),
  };
}
