import { Quaternion, Vector3 } from 'three';
import { describe, expect, it } from 'vitest';
import { toSceneVec } from '@/scene/coords';
import { barTransform } from './barTransform';

describe('barTransform', () => {
  it('centres the bar and gives its length', () => {
    const t = barTransform([0, 0, 0], [2, 0, 0]);
    expect(t.length).toBeCloseTo(2);
    expect(t.position).toEqual([1, 0, -0]);
  });

  it('rotates the unit cylinder axis onto the segment', () => {
    const from: [number, number, number] = [0.2, 0.4, 0.1];
    const to: [number, number, number] = [0.5, -0.3, 0.9];
    const t = barTransform(from, to);
    const axis = new Vector3(0, 1, 0).applyQuaternion(new Quaternion(...t.quaternion));
    const expected = new Vector3(...toSceneVec(to))
      .sub(new Vector3(...toSceneVec(from)))
      .normalize();
    expect(axis.distanceTo(expected)).toBeCloseTo(0, 6);
  });

  it('handles a zero-length bar', () => {
    expect(barTransform([1, 1, 1], [1, 1, 1]).length).toBe(0);
  });
});
