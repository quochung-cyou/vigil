/**
 * The points the care home's camera frames (pure): a box over a floor
 * area, tall enough for the cut-away walls and standing people. The stage
 * kit's rig (scene/camera/StageCameraRig) fits them into the free screen.
 */
import type { Bounds2 } from '@/data/home/wingDerive';
import type { Vec3 } from '@/lib/vec';

/** Height of the framed box: cut-away walls and standing people stay in view [D]. */
export const FRAME_HEIGHT_M = 1.6;

export function boxPoints(b: Bounds2, height = FRAME_HEIGHT_M): Vec3[] {
  const out: Vec3[] = [];
  for (const x of [b.min[0], b.max[0]]) {
    for (const y of [b.min[1], b.max[1]]) {
      out.push([x, y, 0], [x, y, height]);
    }
  }
  return out;
}
