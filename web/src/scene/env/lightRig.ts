/**
 * Where the lights go for a layout (pure): the moon shines in through the
 * windows from outside, the warm key light comes from above the viewer's side.
 */
import type { Layout } from '@/data/contract';
import { boundsCenter, boundsOf, normalize2 } from '@/lib/geometry2d';
import type { Vec2, Vec3 } from '@/lib/vec';
import { classifyWall } from '@/scene/apartment/wallGeometry';

export interface LightRig {
  center: Vec3;
  /** Half the larger footprint side, metres (for shadow camera bounds). */
  radius: number;
  /** World positions of the moon and key lights. */
  moon: Vec3;
  key: Vec3;
}

/** Average outward normal of the window walls; south if there are no windows. */
export function windowDirection(layout: Layout): Vec2 {
  let x = 0;
  let y = 0;
  for (const o of layout.openings) {
    if (o.kind !== 'Window') continue;
    const wall = layout.walls.find((w) => w.id === o.wallId);
    const cls = wall ? classifyWall(wall, layout.rooms) : null;
    if (cls?.kind === 'exterior') {
      x += cls.outward[0] * o.widthM;
      y += cls.outward[1] * o.widthM;
    }
  }
  return x === 0 && y === 0 ? [0, -1] : normalize2([x, y]);
}

export function lightRig(layout: Layout, cameraAzimuth: number): LightRig {
  const b = boundsOf(layout.rooms.flatMap((r) => r.polygon));
  const [cx, cy] = boundsCenter(b);
  const radius = Math.max(b.maxX - b.minX, b.maxY - b.minY) / 2;
  const win = windowDirection(layout);
  // Low moon (about 32° up) a little off the window normal, so light patches fall across the floor.
  const moonDir = normalize2([win[0] * 0.94 - win[1] * 0.34, win[1] * 0.94 + win[0] * 0.34]);
  const d = radius + 8;
  const keyAz = cameraAzimuth + 0.5;
  return {
    center: [cx, cy, 0],
    radius,
    moon: [cx + moonDir[0] * d, cy + moonDir[1] * d, d * 0.62],
    key: [cx + Math.cos(keyAz) * d, cy + Math.sin(keyAz) * d, d * 1.4],
  };
}
