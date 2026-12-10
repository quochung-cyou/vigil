/**
 * Pure camera maths for the architectural view: which side to look from,
 * where the camera sits for an azimuth/elevation, and how far back (or, for
 * the orthographic ward camera, how much zoom) fits a set of points into the
 * free part of the screen.
 *
 * The twin uses one perspective camera with a long lens (ISO_FOV_DEG): it
 * keeps the isometric framing of an orthographic view, with a little depth,
 * and the same camera can fly to the ceiling camera's own pose.
 */
import type { Layout } from '@/data/contract';
import { boundsCenter, boundsOf, centroid, dot2, normalize2, sub2 } from '@/lib/geometry2d';
import type { Vec2, Vec3 } from '@/lib/vec';
import { classifyWall } from '@/scene/apartment/wallGeometry';
import { toSceneVec, type SceneVec3 } from '@/scene/coords';

/** Elevation of the architectural view (true isometric is 35.26°). */
export const ISO_ELEVATION = (38 * Math.PI) / 180;
export const CAMERA_DISTANCE = 40;
/** Vertical field of view of the architectural presets, degrees [D]: a long lens, so depth
 *  barely changes size (near-isometric) while perspective still reads as 3D. */
export const ISO_FOV_DEG = 12;

/** Horizontal unit vector (world) from the model toward a camera at this azimuth. */
export function azimuthVector(azimuth: number): Vec2 {
  return [Math.cos(azimuth), Math.sin(azimuth)];
}

/** Weight of "look at the bedroom from its open side" against "windows at the back". */
const BEDROOM_WEIGHT = 0.5;

/**
 * Pick the diagonal view that keeps windows on the far walls (so moonlight
 * falls toward the viewer) and, among those, the one that looks into the
 * bedroom from outside the apartment, so no interior wall stands between
 * the camera and the bed, where night events happen.
 */
export function preferredAzimuth(layout: Layout): number {
  const candidates = [1, 3, 5, 7].map((k) => (k * Math.PI) / 4);
  const windowNormals: Vec2[] = layout.openings
    .filter((o) => o.kind === 'Window')
    .flatMap((o) => {
      const wall = layout.walls.find((w) => w.id === o.wallId);
      const cls = wall ? classifyWall(wall, layout.rooms) : null;
      return cls?.kind === 'exterior' ? [cls.outward] : [];
    });
  const all = layout.rooms.flatMap((r) => r.polygon);
  const bedroom = layout.rooms.find((r) => r.kind === 'Bedroom');
  const bedroomSide: Vec2 =
    bedroom && all.length > 0
      ? normalize2(sub2(centroid(bedroom.polygon), boundsCenter(boundsOf(all))))
      : [0, 0];
  let best = candidates[0] ?? Math.PI / 4;
  let bestScore = -Infinity;
  for (const az of candidates) {
    const v = azimuthVector(az);
    const score =
      windowNormals.reduce((s, n) => s - dot2(n, v), 0) + BEDROOM_WEIGHT * dot2(bedroomSide, v);
    if (score > bestScore + 1e-9) {
      best = az;
      bestScore = score;
    }
  }
  return best;
}

/** Camera position (scene coords) around a scene-space target. */
export function cameraPosition(
  target: SceneVec3,
  azimuth: number,
  elevation = ISO_ELEVATION,
  distance = CAMERA_DISTANCE,
): SceneVec3 {
  const h = Math.cos(elevation) * distance;
  const offset = toSceneVec([
    Math.cos(azimuth) * h,
    Math.sin(azimuth) * h,
    Math.sin(elevation) * distance,
  ]);
  return [target[0] + offset[0], target[1] + offset[1], target[2] + offset[2]];
}

/** The eight corners of the layout's footprint, from the floor to the ceiling (world). */
export function layoutCorners(layout: Layout): Vec3[] {
  const b = boundsOf(layout.rooms.flatMap((r) => r.polygon));
  const z = layout.ceilingHeightM;
  return [0, z].flatMap((h) => [
    [b.minX, b.minY, h] as Vec3,
    [b.maxX, b.minY, h] as Vec3,
    [b.maxX, b.maxY, h] as Vec3,
    [b.minX, b.maxY, h] as Vec3,
  ]);
}

/** Corners of a box around a floor point (world), for close-up presets. */
export function boxCorners(center: Vec2, halfSize: number, height: number): Vec3[] {
  const [x, y] = center;
  return [0, height].flatMap((h) => [
    [x - halfSize, y - halfSize, h] as Vec3,
    [x + halfSize, y - halfSize, h] as Vec3,
    [x + halfSize, y + halfSize, h] as Vec3,
    [x - halfSize, y + halfSize, h] as Vec3,
  ]);
}

export interface ViewBasis {
  /** Camera right and up axes in scene coordinates (unit). */
  right: SceneVec3;
  up: SceneVec3;
  /** From the camera toward the target (unit). */
  forward: SceneVec3;
}

/** Right/up/forward axes of a camera at this azimuth/elevation looking at the target. */
export function viewBasis(azimuth: number, elevation = ISO_ELEVATION): ViewBasis {
  // Back (scene) points from the target to the camera.
  const back = toSceneVec([
    Math.cos(azimuth) * Math.cos(elevation),
    Math.sin(azimuth) * Math.cos(elevation),
    Math.sin(elevation),
  ]);
  const right: SceneVec3 = normalize3(cross3([0, 1, 0], back));
  const up: SceneVec3 = normalize3(cross3(back, right));
  return { right, up, forward: [-back[0], -back[1], -back[2]] };
}

/** Focal length in pixels of a perspective camera with this vertical FOV on a canvas this tall. */
export function focalPx(canvasHeight: number, vFovDeg: number): number {
  return canvasHeight / 2 / Math.tan(((vFovDeg / 2) * Math.PI) / 180);
}

/**
 * Distance from `target` (scene) along −forward at which a perspective camera
 * with focal length `focal` (pixels) shows every world point inside a
 * `width × height` viewport centred on the target's projection, leaving
 * `margin` (fraction) free: the perspective counterpart of fitZoom.
 *
 * A point at view offsets (x, y) and depth offset z from the target (camera
 * space) lands |x|·f/(d + z) pixels from the centre, so it fits when
 * d ≥ |x|·f/(w/2) − z (and likewise for y); the answer is the largest such d,
 * exact, no search. As f/d → const the result tends to fitZoom's framing.
 */
export function fitDistance(
  points: readonly Vec3[],
  target: SceneVec3,
  basis: ViewBasis,
  focal: number,
  width: number,
  height: number,
  margin = 0.08,
): number {
  if (points.length === 0 || width <= 0 || height <= 0) return CAMERA_DISTANCE;
  const halfW = (width * (1 - margin)) / 2;
  const halfH = (height * (1 - margin)) / 2;
  let d = 0;
  for (const p of points) {
    const s = toSceneVec(p);
    const rel: SceneVec3 = [s[0] - target[0], s[1] - target[1], s[2] - target[2]];
    const x = Math.abs(dot3(rel, basis.right));
    const y = Math.abs(dot3(rel, basis.up));
    const z = dot3(rel, basis.forward);
    d = Math.max(d, (x * focal) / halfW - z, (y * focal) / halfH - z);
  }
  return d;
}

/**
 * Orthographic zoom (pixels per metre) that fits world points into a
 * viewport of `width × height` pixels, leaving `margin` (fraction) free.
 * Also returns the centre of the points' projection as a world-space offset.
 */
export function fitZoom(
  points: readonly Vec3[],
  basis: ViewBasis,
  width: number,
  height: number,
  margin = 0.08,
): number {
  if (points.length === 0 || width <= 0 || height <= 0) return 1;
  let minX = Infinity;
  let maxX = -Infinity;
  let minY = Infinity;
  let maxY = -Infinity;
  for (const p of points) {
    const s = toSceneVec(p);
    const x = dot3(s, basis.right);
    const y = dot3(s, basis.up);
    minX = Math.min(minX, x);
    maxX = Math.max(maxX, x);
    minY = Math.min(minY, y);
    maxY = Math.max(maxY, y);
  }
  const spanX = Math.max(1e-3, maxX - minX);
  const spanY = Math.max(1e-3, maxY - minY);
  return Math.min((width * (1 - margin)) / spanX, (height * (1 - margin)) / spanY);
}

/** Centre of world points (the camera target for a preset), scene coords. */
export function centerOf(points: readonly Vec3[]): SceneVec3 {
  const n = Math.max(1, points.length);
  const sum = points.reduce<Vec3>(
    (acc, p) => [acc[0] + p[0], acc[1] + p[1], acc[2] + p[2]],
    [0, 0, 0],
  );
  return toSceneVec([sum[0] / n, sum[1] / n, sum[2] / n]);
}

function cross3(a: SceneVec3, b: SceneVec3): SceneVec3 {
  return [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
}

function dot3(a: SceneVec3, b: SceneVec3): number {
  return a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
}

function normalize3(v: SceneVec3): SceneVec3 {
  const l = Math.hypot(v[0], v[1], v[2]) || 1;
  return [v[0] / l, v[1] / l, v[2] / l];
}
