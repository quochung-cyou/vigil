import { PerspectiveCamera, Quaternion, Vector3 } from 'three';
import { describe, expect, it } from 'vitest';
import { toSceneVec } from '@/scene/coords';
import { canvasFovDeg, pinholeVFovDeg, sensorCameraPose } from './sensorView';

type V3 = [number, number, number];

// The ceiling camera's spec as the world states it (world.sensors), and its 16:9 output.
const SPEC = {
  mount: [4.38, 0.12, 2.36] as V3,
  axis: [-0.6198450389653472, 0.5498625691751827, -0.5598600563445426] as V3,
  hFovDeg: 102,
  aspect: 324 / 576,
};

// What vigil-optics states for the same camera (renders.json): the image basis and the
// equidistant focal length of its 1152×648 image. The view must agree with it.
const OPTICS = {
  imageRight: [0.6636146219330458, 0.7480746176396181, 0] as V3,
  imageDown: [0.41881709758163876, -0.3715313196264973, -0.8285871814781384] as V3,
  fPx: 647.1052745006945,
  heightPx: 648,
};

function camera(pose: ReturnType<typeof sensorCameraPose>, aspect = 576 / 324) {
  const c = new PerspectiveCamera(pose.vFovDeg, aspect, 0.05, 50);
  c.position.set(...pose.position);
  c.quaternion.copy(new Quaternion(...pose.quaternion));
  c.updateMatrixWorld(true);
  return c;
}

/** Normalised device coordinates of a world point. */
const ndc = (c: PerspectiveCamera, world: V3) => new Vector3(...toSceneVec(world)).project(c);

describe('sensorCameraPose', () => {
  const pose = sensorCameraPose(SPEC);
  const c = camera(pose);
  const ahead = (dir: V3 = [0, 0, 0]) =>
    SPEC.mount.map((m, i) => m + 2 * SPEC.axis[i]! + 0.3 * dir[i]!) as V3;

  it('sits at the mount and looks along the axis', () => {
    expect(pose.position).toEqual(toSceneVec(SPEC.mount));
    const p = ndc(c, ahead());
    expect(p.x).toBeCloseTo(0, 6);
    expect(p.y).toBeCloseTo(0, 6);
  });

  it("puts the optics simulator's image-right on the right and image-down at the bottom", () => {
    expect(ndc(c, ahead(OPTICS.imageRight)).x).toBeGreaterThan(0.1);
    expect(Math.abs(ndc(c, ahead(OPTICS.imageRight)).y)).toBeLessThan(1e-6);
    expect(ndc(c, ahead(OPTICS.imageDown)).y).toBeLessThan(-0.1);
    expect(Math.abs(ndc(c, ahead(OPTICS.imageDown)).x)).toBeLessThan(1e-6);
  });

  it("matches the optics simulator's fisheye focal length at the image centre", () => {
    const fromOptics = (2 * Math.atan(OPTICS.heightPx / 2 / OPTICS.fPx) * 180) / Math.PI;
    expect(pose.vFovDeg).toBeCloseTo(fromOptics, 6);
    expect(pose.vFovDeg).toBeCloseTo(53.19, 2);
    // A point imaged f·θ px from the centre on the fisheye is f·tanθ on the pinhole: equal near the centre.
    const theta = 0.05;
    const yNdc = Math.tan(theta) / Math.tan((pose.vFovDeg / 2) * (Math.PI / 180));
    expect(yNdc * (OPTICS.heightPx / 2)).toBeCloseTo(OPTICS.fPx * theta, 0);
  });
});

describe('field of view helpers', () => {
  it('derives the pinhole field from the horizontal fisheye field and the image aspect', () => {
    // Square image, 90° fisheye: tan(φ/2) = θ/2 = π/4.
    expect(pinholeVFovDeg(90, 1)).toBeCloseTo((2 * Math.atan(Math.PI / 4) * 180) / Math.PI, 9);
  });

  it('widens the canvas FOV so the free area keeps the camera field', () => {
    expect(canvasFovDeg(50, 1000, 1000)).toBeCloseTo(50, 9);
    const wide = canvasFovDeg(50, 1000, 820);
    expect(Math.tan((wide / 2) * (Math.PI / 180)) * (820 / 1000)).toBeCloseTo(
      Math.tan(25 * (Math.PI / 180)),
      9,
    );
  });
});
