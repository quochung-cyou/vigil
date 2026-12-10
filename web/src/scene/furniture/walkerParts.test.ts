import { describe, expect, it } from 'vitest';
import type { Furniture, Layout } from '@/data/contract';
import type { Vec3 } from '@/lib/vec';
import { inferOrientation } from './orientation';
import { walkerGripsLocal, walkerPartsCanonical, walkerPartsLocal } from './walkerParts';
import spec from './walkerSpec.json';

/** The renderer and the website must agree this closely (5 mm). */
const TOL_M = 0.005;

interface SpecPart {
  kind: string;
  a: Vec3;
  b: Vec3;
  r: number;
}
interface SpecCase {
  sizeM: Vec3;
  parts: SpecPart[];
  grips: [Vec3, Vec3];
}
const cases = spec.cases as unknown as SpecCase[];

/** Largest coordinate difference; NaN (a failed comparison) if the lengths differ. */
function maxDiff(a: readonly number[], b: readonly number[]): number {
  if (a.length !== b.length) return NaN;
  return a.reduce((m, v, i) => Math.max(m, Math.abs(v - (b[i] ?? NaN))), 0);
}

const walkerItem = (sizeM: Vec3): Furniture => ({
  id: 'walker',
  kind: 'Walker',
  position: [0, 0],
  yawRad: 0,
  sizeM,
  movable: true,
});

const emptyLayout = {
  furniture: [],
  rooms: [],
  walls: [],
  openings: [],
  zones: [],
} as unknown as Layout;

/** Canonical model point → walker local frame, by the rotation FurnitureItem applies. */
function canonicalToLocal(p: Vec3, canonicalYaw: number): Vec3 {
  const c = Math.cos(canonicalYaw);
  const s = Math.sin(canonicalYaw);
  return [c * p[0] - s * p[1], s * p[0] + c * p[1], p[2]];
}

const midpoint = (a: Vec3, b: Vec3): Vec3 => [
  (a[0] + b[0]) / 2,
  (a[1] + b[1]) / 2,
  (a[2] + b[2]) / 2,
];

describe('walker geometry shared with the IR renderer (walkerSpec.json)', () => {
  it('has the reference cases the Rust tool writes', () => {
    expect(spec.format).toBe('vigil-walker-spec/1');
    expect(cases.length).toBeGreaterThanOrEqual(3);
  });

  for (const c of cases) {
    const [len, wid, h] = c.sizeM;
    it(`builds the renderer's parts for sizeM ${c.sizeM.join(' × ')}`, () => {
      const parts = walkerPartsLocal(len, wid, h);
      expect(parts.map((p) => p.kind)).toEqual(c.parts.map((p) => p.kind));
      const worst = parts.reduce((m, p, i) => {
        const q = c.parts[i];
        if (!q) return NaN;
        return Math.max(m, maxDiff(p.a, q.a), maxDiff(p.b, q.b), Math.abs(p.r - q.r));
      }, 0);
      expect(worst).toBeLessThan(TOL_M);
      expect(worst).toBeLessThan(1e-12);
    });

    it(`puts the grips where the posing code holds them for sizeM ${c.sizeM.join(' × ')}`, () => {
      const [left, right] = walkerGripsLocal(len, wid, h);
      expect(maxDiff(left, c.grips[0])).toBeLessThan(1e-12);
      expect(maxDiff(right, c.grips[1])).toBeLessThan(1e-12);
    });
  }

  it('draws the grips at the renderer grips through FurnitureItem (axis convention end to end)', () => {
    const c = cases[0];
    if (!c) throw new Error('walkerSpec.json has no cases');
    const [len, wid, h] = c.sizeM;
    const o = inferOrientation(walkerItem(c.sizeM), emptyLayout);
    // A walker's front is its heading, so the model gets w across (sizeM[1]) and d along (sizeM[0]).
    expect(o.width).toBe(wid);
    expect(o.depth).toBe(len);
    const drawn = walkerPartsCanonical(o.width, o.depth, h)
      .filter((p) => p.kind === 'grip')
      .map((p) => canonicalToLocal(midpoint(p.a, p.b), o.canonicalYaw))
      .sort((p, q) => q[1] - p[1]);
    expect(drawn.length).toBe(2);
    expect(maxDiff(drawn[0] ?? [], c.grips[0])).toBeLessThan(TOL_M);
    expect(maxDiff(drawn[1] ?? [], c.grips[1])).toBeLessThan(TOL_M);
    // The user's side is −x (behind the walker), the grips at the top.
    expect(drawn[0]?.[0]).toBeLessThan(0);
    expect(drawn[0]?.[2]).toBeCloseTo(h, 9);
  });
});
