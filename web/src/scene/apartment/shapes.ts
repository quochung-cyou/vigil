import { Shape } from 'three';
import type { Vec2 } from '@/lib/vec';

/** World-XY shape of a polygon (laid on the floor with FLOOR_ROTATION). */
export function polygonShape(polygon: readonly Vec2[]): Shape {
  const shape = new Shape();
  polygon.forEach(([x, y], i) => (i === 0 ? shape.moveTo(x, y) : shape.lineTo(x, y)));
  shape.closePath();
  return shape;
}
