/**
 * A lying resident as a point cloud (the privacy look): torso, pelvis and
 * head sampled on ellipsoid shells, in a local frame with x toward the head,
 * y to the left, z up, origin at the pelvis on the mattress. Each point also
 * gets a chest weight (0…1) so the shader can lift the chest with breathing.
 */
import { seededRandom } from '@/lib/random';

export interface Ellipsoid {
  centre: [number, number, number];
  radii: [number, number, number];
  /** Share of the points. */
  share: number;
}

/** Proportions of a lying adult (metres), pelvis at the origin. */
export const LYING_BODY: readonly Ellipsoid[] = [
  { centre: [0.32, 0, 0.1], radii: [0.26, 0.19, 0.1], share: 0.42 },
  { centre: [0, 0, 0.08], radii: [0.17, 0.18, 0.09], share: 0.2 },
  { centre: [-0.48, 0.1, 0.06], radii: [0.4, 0.07, 0.06], share: 0.12 },
  { centre: [-0.48, -0.1, 0.06], radii: [0.4, 0.07, 0.06], share: 0.12 },
  { centre: [0.73, 0, 0.1], radii: [0.11, 0.09, 0.09], share: 0.14 },
];

/** Chest centre and radius in the same frame: the region that moves with breathing. */
export const CHEST: { centre: [number, number]; radius: number } = {
  centre: [0.34, 0],
  radius: 0.24,
};

export interface TorsoCloud {
  positions: Float32Array;
  weights: Float32Array;
  count: number;
}

export function torsoCloud(count: number, seed = 1): TorsoCloud {
  const rand = seededRandom(seed);
  const positions = new Float32Array(count * 3);
  const weights = new Float32Array(count);
  let i = 0;
  const total = LYING_BODY.reduce((s, e) => s + e.share, 0);
  LYING_BODY.forEach((part, index) => {
    const n =
      index === LYING_BODY.length - 1 ? count - i : Math.round((part.share / total) * count);
    for (let k = 0; k < n && i < count; k++, i++) {
      // Upper hemisphere only: the sensor looks down; the mattress hides the rest.
      const u = rand() * Math.PI * 2;
      const v = Math.acos(rand());
      const jitter = 1 + (rand() - 0.5) * 0.06;
      const x = part.centre[0] + part.radii[0] * Math.sin(v) * Math.cos(u) * jitter;
      const y = part.centre[1] + part.radii[1] * Math.sin(v) * Math.sin(u) * jitter;
      const z = part.centre[2] + part.radii[2] * Math.cos(v) * jitter;
      positions.set([x, y, z], i * 3);
      const r = Math.hypot(x - CHEST.centre[0], y - CHEST.centre[1]) / CHEST.radius;
      weights[i] = r < 1 ? (1 - r * r) * Math.min(1, Math.max(0, z / 0.12)) : 0;
    }
  });
  return { positions, weights, count };
}
