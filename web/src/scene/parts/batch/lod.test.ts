import { OrthographicCamera, PerspectiveCamera } from 'three';
import { describe, expect, it } from 'vitest';
import { cellKey, chooseLevel, FLOOR_LOD, pxPerMetre } from './lod';

function lookingDown(distance: number, fov = 12): PerspectiveCamera {
  const cam = new PerspectiveCamera(fov, 1.6, 0.1, 1000);
  cam.position.set(0, distance, 0);
  cam.lookAt(0, 0, 0);
  cam.updateMatrixWorld(true);
  return cam;
}

describe('pxPerMetre', () => {
  it('is the viewport height over the metres the view spans at the floor', () => {
    const cam = lookingDown(50, 12);
    const metres = 2 * 50 * Math.tan((6 * Math.PI) / 180);
    expect(pxPerMetre(cam, 1000)).toBeCloseTo(1000 / metres, 6);
  });

  it('halves when the camera is twice as far', () => {
    expect(pxPerMetre(lookingDown(100), 1000)).toBeCloseTo(pxPerMetre(lookingDown(50), 1000) / 2, 6);
  });

  it('uses the fallback distance when the view misses the floor, and is infinite for non-perspective cameras', () => {
    const cam = new PerspectiveCamera(12, 1, 0.1, 100);
    cam.position.set(0, 2, 0);
    cam.lookAt(0, 3, 0);
    cam.updateMatrixWorld(true);
    const metres = 2 * 10 * Math.tan((6 * Math.PI) / 180);
    expect(pxPerMetre(cam, 500, 10)).toBeCloseTo(500 / metres, 6);
    expect(pxPerMetre(new OrthographicCamera(), 500)).toBe(Infinity);
  });
});

describe('chooseLevel', () => {
  const { highPxPerM: hi, midPxPerM: mid, hysteresis: h } = FLOOR_LOD;

  it('picks the band for a clear scale', () => {
    expect(chooseLevel(hi * 2, 2, FLOOR_LOD)).toBe(0);
    expect(chooseLevel((hi + mid) / 2, 2, FLOOR_LOD)).toBe(1);
    expect(chooseLevel(mid / 3, 0, FLOOR_LOD)).toBe(2);
  });

  it('holds the current level near a boundary (hysteresis)', () => {
    // Just above the full-detail boundary: stay at level 1 until clearly above.
    expect(chooseLevel(hi * (1 + h / 2), 1, FLOOR_LOD)).toBe(1);
    expect(chooseLevel(hi * (1 + 2 * h), 1, FLOOR_LOD)).toBe(0);
    // Just below it: stay at full detail until clearly below.
    expect(chooseLevel(hi * (1 - h / 2), 0, FLOOR_LOD)).toBe(0);
    expect(chooseLevel(hi * (1 - 2 * h), 0, FLOOR_LOD)).toBe(1);
  });

  it('a whole-floor view is level 2, an apartment view is reduced or full', () => {
    // 40 m of floor on a 900 px viewport vs 9 m and 6 m.
    expect(chooseLevel(900 / 40, 0, FLOOR_LOD)).toBe(2);
    expect(chooseLevel(900 / 9, 2, FLOOR_LOD)).toBe(1);
    expect(chooseLevel(900 / 6, 2, FLOOR_LOD)).toBe(0);
  });
});

describe('cellKey', () => {
  it('bins floor points into cells', () => {
    expect(cellKey(0.5, 0.5, 6)).toBe('0,0');
    expect(cellKey(6.1, -0.1, 6)).toBe('1,-1');
  });
});
