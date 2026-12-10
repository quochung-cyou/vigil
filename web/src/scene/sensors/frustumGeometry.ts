/**
 * Field-of-view geometry for a sensor (pure, world frame): the four corner
 * rays of a [horizontal, vertical] FOV around the optical axis, cut at the
 * floor or at the sensor's range, plus an orthonormal basis for cones.
 */
import type { Vec2, Vec3 } from '@/lib/vec';

export interface SensorBasis {
  forward: Vec3;
  right: Vec3;
  up: Vec3;
}

export const norm = (v: Vec3): Vec3 => {
  const l = Math.hypot(v[0], v[1], v[2]) || 1;
  return [v[0] / l, v[1] / l, v[2] / l];
};
export const cross = (a: Vec3, b: Vec3): Vec3 => [
  a[1] * b[2] - a[2] * b[1],
  a[2] * b[0] - a[0] * b[2],
  a[0] * b[1] - a[1] * b[0],
];

/** Basis around an axis; "up" leans toward world +z (or +x for a vertical axis). */
export function sensorBasis(axis: Vec3): SensorBasis {
  const forward = norm(axis);
  const hint: Vec3 = Math.abs(forward[2]) > 0.98 ? [1, 0, 0] : [0, 0, 1];
  const right = norm(cross(forward, hint));
  const up = cross(right, forward);
  return { forward, right, up };
}

/**
 * The basis of a registered image frame (`RegisteredSensor`: optical axis,
 * image right, image down), taken as given rather than derived from the axis,
 * so its roll is the registration's.
 */
export function imageBasis(axis: Vec3, right: Vec3, down: Vec3): SensorBasis {
  const d = norm(down);
  return { forward: norm(axis), right: norm(right), up: [-d[0], -d[1], -d[2]] };
}

/** Ray parameter where the horizontal projection of a ray first leaves a polygon (walls). */
export function wallHit(origin: Vec3, dir: Vec3, polygon: readonly Vec2[]): number {
  let best = Infinity;
  for (let i = 0; i < polygon.length; i++) {
    const a = polygon[i];
    const b = polygon[(i + 1) % polygon.length];
    if (!a || !b) continue;
    const ex = b[0] - a[0];
    const ey = b[1] - a[1];
    const den = dir[0] * ey - dir[1] * ex;
    if (Math.abs(den) < 1e-9) continue;
    const t = ((a[0] - origin[0]) * ey - (a[1] - origin[1]) * ex) / den;
    const s = ((a[0] - origin[0]) * dir[1] - (a[1] - origin[1]) * dir[0]) / den;
    if (t > 1e-6 && s >= 0 && s <= 1) best = Math.min(best, t);
  }
  return best;
}

/**
 * Where a ray from `origin` along `dir` stops: the floor (z = 0), the walls
 * of `room` (if given), or the end of `range`, whichever comes first.
 */
export function rayEnd(
  origin: Vec3,
  dir: Vec3,
  range: number,
  room?: readonly Vec2[],
): { point: Vec3; onFloor: boolean } {
  const floorT = dir[2] < -1e-6 ? -origin[2] / dir[2] : Infinity;
  const wallT = room ? wallHit(origin, dir, room) : Infinity;
  const t = Math.min(floorT, wallT, range);
  return {
    point: [origin[0] + dir[0] * t, origin[1] + dir[1] * t, Math.max(0, origin[2] + dir[2] * t)],
    onFloor: t === floorT,
  };
}

/**
 * The four corner points of the field of view (in order around the frame),
 * for a full FOV of [h, v] degrees. A wide lens is modelled as a rectilinear
 * pyramid capped at 85° from the axis.
 */
export function frustumCorners(
  mount: Vec3,
  axis: Vec3,
  fovDeg: [number, number],
  range: number,
  room?: readonly Vec2[],
): { point: Vec3; onFloor: boolean }[] {
  const { forward, right, up } = sensorBasis(axis);
  const cap = (deg: number) => Math.tan((Math.min(deg / 2, 85) * Math.PI) / 180);
  const th = cap(fovDeg[0]);
  const tv = cap(fovDeg[1]);
  return (
    [
      [-1, 1],
      [1, 1],
      [1, -1],
      [-1, -1],
    ] as const
  ).map(([sx, sy]) => {
    const dir = norm([
      forward[0] + right[0] * th * sx + up[0] * tv * sy,
      forward[1] + right[1] * th * sx + up[1] * tv * sy,
      forward[2] + right[2] * th * sx + up[2] * tv * sy,
    ]);
    return rayEnd(mount, dir, range, room);
  });
}

/**
 * A field of view as a soft volume (sensors/beamMaterial): the pyramid from
 * the lens to the four corners, in a local frame where +y runs along the
 * optical axis from 0 at the lens to 1 at the farthest corner (the beam
 * shader fades along it), with the basis and uniform scale `length` that
 * take it back to the world. Four side triangles, 12 vertices.
 */
export function frustumVolume(
  mount: Vec3,
  axis: Vec3,
  corners: readonly Vec3[],
): { positions: Float32Array; basis: SensorBasis; length: number } {
  const basis = sensorBasis(axis);
  const { local, length } = toLocal(mount, basis, corners);
  const positions = new Float32Array(local.length * 9);
  local.forEach((p, i) => {
    const q = local[(i + 1) % local.length] ?? p;
    positions.set(
      [
        0,
        0,
        0,
        p[0] / length,
        p[1] / length,
        p[2] / length,
        q[0] / length,
        q[1] / length,
        q[2] / length,
      ],
      i * 9,
    );
  });
  return { positions, basis, length };
}

/**
 * World points in a sensor's local frame (right, along the axis, up), and
 * the farthest along-axis distance that scales them to 0..1 for the beam
 * shader: the one frame every field-of-view volume is drawn in.
 */
export function toLocal(
  mount: Vec3,
  basis: SensorBasis,
  points: readonly Vec3[],
): { local: Vec3[]; length: number } {
  const local = points.map((c): Vec3 => {
    const d: Vec3 = [c[0] - mount[0], c[1] - mount[1], c[2] - mount[2]];
    const dot = (v: Vec3) => d[0] * v[0] + d[1] * v[1] + d[2] * v[2];
    return [dot(basis.right), dot(basis.forward), dot(basis.up)];
  });
  return { local, length: Math.max(1e-6, ...local.map((p) => p[1])) };
}
