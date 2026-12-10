/** Placement of window/door trim in a wall's frame (pure). */
import type { Opening, Wall } from '@/data/contract';
import { add2, scale2 } from '@/lib/geometry2d';
import type { Vec3 } from '@/lib/vec';
import { wallFrame } from './wallGeometry';

export interface TrimBox {
  center: Vec3;
  /** [along the wall, across, height]. */
  size: Vec3;
}

const FRAME = 0.05;

/** Point on the wall's centre line at along-wall u and height z, offset across by `n`. */
function at(wall: Wall, u: number, z: number, n = 0): Vec3 {
  const f = wallFrame(wall);
  const p = add2(add2(f.start, scale2(f.dir, u)), scale2(f.normal, n));
  return [p[0], p[1], z];
}

/** Frame members and glass of a window, or jambs and head of a door. */
export function openingTrim(wall: Wall, o: Opening): { frame: TrimBox[]; glass: TrimBox | null } {
  const u0 = o.offsetM;
  const u1 = o.offsetM + o.widthM;
  const z0 = o.sillM;
  const z1 = Math.min(wall.heightM, o.sillM + o.heightM);
  const t = wall.thicknessM + 0.012;
  const mid = (u0 + u1) / 2;
  const jambs: TrimBox[] = [
    { center: at(wall, u0 + FRAME / 2, (z0 + z1) / 2), size: [FRAME, t, z1 - z0] },
    { center: at(wall, u1 - FRAME / 2, (z0 + z1) / 2), size: [FRAME, t, z1 - z0] },
    { center: at(wall, mid, z1 - FRAME / 2), size: [o.widthM, t, FRAME] },
  ];
  if (o.kind === 'Door') return { frame: jambs, glass: null };
  return {
    frame: [
      ...jambs,
      { center: at(wall, mid, z0 + FRAME / 2), size: [o.widthM, t + 0.04, FRAME] },
      { center: at(wall, mid, (z0 + z1) / 2), size: [0.03, 0.05, z1 - z0 - FRAME] },
    ],
    glass: {
      center: at(wall, mid, (z0 + z1) / 2),
      size: [o.widthM - FRAME, 0.012, z1 - z0 - FRAME],
    },
  };
}

/** Top of an opening (for hiding trim when the wall is cut below it). */
export function openingTop(wall: Wall, o: Opening): number {
  return Math.min(wall.heightM, o.sillM + o.heightM);
}
