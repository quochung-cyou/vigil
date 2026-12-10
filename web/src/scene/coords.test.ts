import { Euler, Shape, ShapeGeometry, Vector3 } from 'three';
import { describe, expect, it } from 'vitest';
import { FLOOR_ROTATION, fromScene, toScene, toSceneSize, toSceneVec, yawToScene } from './coords';

describe('coords', () => {
  it('maps world x/y/z to scene x/z/−y', () => {
    expect(toScene([2, 3], 1)).toEqual([2, 1, -3]);
    expect(toSceneVec([2, 3, 1])).toEqual([2, 1, -3]);
    expect(fromScene({ x: 2, z: -3 })).toEqual([2, 3]);
  });

  it('is a proper rotation (keeps handedness)', () => {
    const ex = new Vector3(...toSceneVec([1, 0, 0]));
    const ey = new Vector3(...toSceneVec([0, 1, 0]));
    const ez = new Vector3(...toSceneVec([0, 0, 1]));
    expect(ex.clone().cross(ey).distanceTo(ez)).toBeCloseTo(0);
  });

  it('turns a world yaw into the same heading in the scene', () => {
    const yaw = 0.7;
    const heading = new Vector3(1, 0, 0).applyEuler(new Euler(0, yawToScene(yaw), 0));
    const expected = new Vector3(...toSceneVec([Math.cos(yaw), Math.sin(yaw), 0]));
    expect(heading.distanceTo(expected)).toBeCloseTo(0);
  });

  it('lays a world-XY shape onto the floor at the right place', () => {
    const shape = new Shape();
    shape.moveTo(1, 2);
    shape.lineTo(3, 2);
    shape.lineTo(3, 5);
    const geometry = new ShapeGeometry(shape);
    geometry.rotateX(FLOOR_ROTATION[0]);
    const positions = geometry.getAttribute('position');
    const found = Array.from({ length: positions.count }, (_, i) =>
      new Vector3().fromBufferAttribute(positions, i),
    ).some((p) => p.distanceTo(new Vector3(...toScene([1, 2], 0))) < 1e-6);
    expect(found).toBe(true);
  });

  it('swaps depth and height for box sizes', () => {
    expect(toSceneSize([2, 1, 0.5])).toEqual([2, 0.5, 1]);
  });
});
