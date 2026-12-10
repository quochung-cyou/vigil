/** Where the Day's 24-hour dial sits around an apartment, and what the camera must keep in view. */
import type { Layout } from '@/data/contract';
import { boundsCenter, boundsOf } from '@/lib/geometry2d';
import type { Vec2, Vec3 } from '@/lib/vec';
import { boxCorners } from '@/scene/camera/cameraMath';

export interface DialGeometry {
  center: Vec2;
  radius: number;
  /** The dial's bounding box corners, for the camera's framing. */
  framePoints: Vec3[];
}

/** The dial just outside the apartment's footprint [D: 0.9 m clear of the walls]. */
export function dialGeometry(layout: Layout): DialGeometry {
  const b = boundsOf(layout.rooms.flatMap((r) => r.polygon));
  const center = boundsCenter(b);
  const radius = Math.hypot(b.maxX - b.minX, b.maxY - b.minY) / 2 + 0.9;
  return { center, radius, framePoints: boxCorners(center, radius + 0.8, 1.6) };
}
