/**
 * The 3D view from the ceiling camera's own pose, so the twin and the
 * camera panel show the same room from the same point. Everything comes
 * from the camera's spec in the world (world.sensors: mount, axis, field of
 * view) and the size of the image it produces (the stream manifest).
 *
 * Orientation: image right = axis × up with world up = +z, image down =
 * axis × right (the optics simulator's rule; renders.json states the same
 * basis for the shipped camera). three.js cameras look down their local −z
 * with +y up, so the camera's local axes are (right, −down, −axis) in scene
 * coordinates.
 *
 * Field of view: the lens is an equidistant fisheye (r = f·θ) whose focal
 * length the optics simulator anchors on the stated horizontal field:
 * f = (W/2) / (θh/2). A pinhole cannot show the whole fisheye field without
 * distortion, so the view uses a pinhole with that same focal length: equal
 * magnification at the image centre, so objects there line up with the
 * panel; towards the edges the fisheye shows more of the room than this view.
 * Its vertical field: tan(φv/2) = (H/2)/f = (H/W)·(θh/2).
 */
import { Matrix4, Quaternion, Vector3 } from 'three';
import type { Vec3 } from '@/lib/vec';
import { toSceneVec, type SceneVec3 } from '@/scene/coords';

export interface SensorCameraInput {
  mount: Vec3;
  axis: Vec3;
  /** Stated horizontal field of view of the fisheye, degrees (sensor spec fovDeg[0]). */
  hFovDeg: number;
  /** Image height / width of the camera's output (stream manifest). */
  aspect: number;
}

export interface SensorCameraPose {
  position: SceneVec3;
  quaternion: [number, number, number, number];
  /** Vertical field of view of the matching pinhole, degrees. */
  vFovDeg: number;
}

const DEG = Math.PI / 180;

/** Pinhole vertical FOV with the fisheye's focal length (anchored on the horizontal field). */
export function pinholeVFovDeg(hFovDeg: number, aspect: number): number {
  return (2 * Math.atan(aspect * ((hFovDeg / 2) * DEG))) / DEG;
}

const v = (p: Vec3) => new Vector3(...toSceneVec(p));

export function sensorCameraPose(c: SensorCameraInput): SensorCameraPose {
  const forward = v(c.axis).normalize();
  // World up (+z) in scene coordinates is +y.
  const right = new Vector3().crossVectors(forward, new Vector3(0, 1, 0)).normalize();
  const up = new Vector3().crossVectors(right, forward).normalize();
  const back = forward.clone().negate();
  const q = new Quaternion().setFromRotationMatrix(new Matrix4().makeBasis(right, up, back));
  return {
    position: toSceneVec(c.mount),
    quaternion: [q.x, q.y, q.z, q.w],
    vFovDeg: pinholeVFovDeg(c.hFovDeg, c.aspect),
  };
}

/**
 * Full-canvas vertical FOV so the free area between the panels (height
 * `availH` of `canvasH`) spans `vFovDeg`.
 */
export function canvasFovDeg(vFovDeg: number, canvasH: number, availH: number): number {
  return (2 * Math.atan(Math.tan((vFovDeg / 2) * DEG) * (canvasH / Math.max(1, availH)))) / DEG;
}
