/**
 * The website's door leaf is the Rust's: `leafBox` gives the box that
 * `vigil_contract::door::leaf_box` gives, on the cases the Rust writes
 * (contract/generated/doorLeafCases.json, by vigil-scene's
 * `write_the_door_leaf_for_the_web`, kept current by
 * tools/contract/ts_sync.py --check), and the leaf's material is the scene
 * manifest's door material as the Rust wrote it.
 */
import { Color, SRGBColorSpace } from 'three';
import { describe, expect, it } from 'vitest';
import { DOOR_LEAF_CASES as CASES, DOOR_LEAF_MATERIAL, type Layout } from '@/data/contract';
import { createMaterials } from '@/scene/materials/materials';
import { leafBox, OUTSIDE } from './doorLeaf';

/** f32 in the Rust, f64 here: positions of a few metres agree to well under this, m and rad. */
const TOL = 1e-5;

function angleGap(a: number, b: number): number {
  return Math.abs(Math.atan2(Math.sin(a - b), Math.cos(a - b)));
}

/** The largest component difference of two equal-length vectors (Infinity if the lengths differ). */
function gap(a: readonly number[], b: readonly number[]): number {
  if (a.length !== b.length) return Infinity;
  return Math.max(...a.map((x, i) => Math.abs(x - (b[i] ?? NaN))));
}

describe('leafBox', () => {
  it('gives the Rust leaf_box on every case it wrote', () => {
    expect(CASES.cases.length).toBeGreaterThanOrEqual(40);
    for (const c of CASES.cases) {
      const layout = (CASES.layouts as Record<string, unknown>)[c.layout] as Layout;
      const got = leafBox(layout, c.openingId, c.openRad);
      const want = c.leaf;
      const what = `${c.layout} ${c.openingId} at ${c.openRad} rad`;
      if (!want) {
        expect(got, what).toBeNull();
        continue;
      }
      expect(got, what).not.toBeNull();
      if (!got) continue;
      expect(gap(got.centre, want.centre), what).toBeLessThan(TOL);
      expect(gap(got.hinge, want.hinge), what).toBeLessThan(TOL);
      expect(gap(got.zM, want.zM), what).toBeLessThan(TOL);
      expect(gap(got.sizeM, want.sizeM), what).toBeLessThan(TOL);
      expect(angleGap(got.yawRad, want.yawRad), what).toBeLessThan(TOL);
    }
  });

  it('covers both hinge ends, both swing sides, a wall at an angle and a leaf opening outside', () => {
    const kinds = new Set(CASES.cases.filter((c) => c.leaf).map((c) => c.layout));
    expect(kinds.size).toBeGreaterThanOrEqual(4);
    expect(CASES.cases.some((c) => c.leaf === null)).toBe(true);
    // The patio door's kind: one room, the leaf swinging to the side no room is on.
    const outside = (CASES.layouts as Record<string, unknown>)['start-outside'] as Layout | undefined;
    expect(outside?.openings[0]?.leaf?.swingsInto).toBe(OUTSIDE);
    expect(kinds.has('start-outside')).toBe(true);
  });

  it('draws the leaf in the scene manifest door material', () => {
    expect(DOOR_LEAF_MATERIAL.id).toBe('door_wood');
    const m = createMaterials().doorWood;
    const [r = 0, g = 0, b = 0] = DOOR_LEAF_MATERIAL.pbr.baseColor;
    expect(m.color.equals(new Color().setRGB(r, g, b, SRGBColorSpace))).toBe(true);
    expect(m.roughness).toBe(DOOR_LEAF_MATERIAL.pbr.roughness);
    expect(m.metalness).toBe(DOOR_LEAF_MATERIAL.pbr.metallic);
  });
});
