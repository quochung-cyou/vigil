import { Quaternion, Vector3 } from 'three';
import type { Vec3 } from '@/lib/vec';
import { toSceneVec } from '@/scene/coords';

const UP = new Vector3(0, 1, 0);

export interface BarTransform {
  position: [number, number, number];
  quaternion: [number, number, number, number];
  length: number;
}

/**
 * Place a unit cylinder (along scene +y, centred) between two world points:
 * midpoint, rotation from +y onto the segment, and the segment length.
 */
export function barTransform(from: Vec3, to: Vec3): BarTransform {
  const a = new Vector3(...toSceneVec(from));
  const b = new Vector3(...toSceneVec(to));
  const dir = b.clone().sub(a);
  const length = dir.length();
  const q = new Quaternion();
  if (length > 1e-9) q.setFromUnitVectors(UP, dir.normalize());
  const mid = a.add(b).multiplyScalar(0.5);
  return { position: [mid.x, mid.y, mid.z], quaternion: [q.x, q.y, q.z, q.w], length };
}
