import { describe, expect, it } from 'vitest';
import { BONE_DOT_M, JOINT_DOT_M, skeletonSamples, type BindJoint } from './skeletonSamples';
import { blendSkin, sampleSurfaces, type SourceSurface } from './surfaceSamples';

/** A unit square in the z = 0 plane: two triangles, area 1 m², +z normals. */
function square(over: Partial<SourceSurface> = {}): SourceSurface {
  return {
    positions: [0, 0, 0, 1, 0, 0, 1, 1, 0, 0, 1, 0],
    normals: [0, 0, 1, 0, 0, 1, 0, 0, 1, 0, 0, 1],
    uvs: [0, 0, 1, 0, 1, 1, 0, 1],
    // Left vertices on bone 0, right vertices on bone 1.
    skinIndex: [0, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0],
    skinWeight: [1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0],
    index: [0, 1, 2, 0, 2, 3],
    toTarget: null,
    boneRemap: null,
    keep: null,
    ...over,
  };
}

/**
 * Correctness tests, CPU-bound: measured up to 5.3 s at host load 275 (full suite).
 *
 * The two tests below check every sample, some 10,000-16,000 expect calls
 * each, so their time follows the host's load. Measured 2026-11-15 at nice 19
 * with no timeout, "uniformly by area" then "blends skin weights":
 * - three full suite runs, load 275-287: 1.3, 3.2 and 5.3 s; 0.8, 3.3 and 5.0 s
 *   (over vitest's 5 s default at load 275);
 * - 10 runs with three other test files, load 160-166 (min / median / max):
 *   0.6 / 1.2 / 2.4 s and 1.0 / 1.5 / 2.5 s.
 * The limit is 3x the worst, 5.3 s, rounded up to the second. Logs:
 * code/target-queue/out/web-full-suite-1.log, -2.log and -3.log,
 * web-slow-four-standalone.log.
 */
const SAMPLE_CHECKS_TIMEOUT_MS = 17_000;

describe('sampleSurfaces', () => {
  it(
    'samples uniformly by area, on the surface, with unit normals',
    () => {
      const s = sampleSurfaces([square()], 4000, 7);
      expect(s.areaM2).toBeCloseTo(1, 6);
      expect(s.keptFraction).toBe(1);
      let left = 0;
      for (let i = 0; i < s.count; i += 1) {
        const x = s.position[i * 3] ?? -1;
        const z = s.position[i * 3 + 2] ?? -1;
        expect(x).toBeGreaterThanOrEqual(0);
        expect(x).toBeLessThanOrEqual(1);
        expect(z).toBe(0);
        expect(s.normal[i * 3 + 2]).toBeCloseTo(1, 6);
        if (x < 0.5) left += 1;
      }
      // Half the area is left of x = 0.5: 2000 ± 4σ (σ ≈ 32).
      expect(Math.abs(left - 2000)).toBeLessThan(130);
    },
    SAMPLE_CHECKS_TIMEOUT_MS,
  );

  it('is reproducible for a seed and every prefix stays uniform', () => {
    const a = sampleSurfaces([square()], 1000, 3);
    const b = sampleSurfaces([square()], 1000, 3);
    expect(Array.from(a.position)).toEqual(Array.from(b.position));
    let left = 0;
    for (let i = 0; i < 200; i += 1) if ((a.position[i * 3] ?? 1) < 0.5) left += 1;
    expect(Math.abs(left - 100)).toBeLessThan(30);
  });

  it('splits samples between surfaces by area', () => {
    const big = square({
      positions: [0, 0, 0, 2, 0, 0, 2, 2, 0, 0, 2, 0],
    });
    const far = square({ toTarget: [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 10, 0, 0, 1] });
    const s = sampleSurfaces([big, far], 5000, 11);
    let onFar = 0;
    for (let i = 0; i < s.count; i += 1) if ((s.position[i * 3] ?? 0) >= 10) onFar += 1;
    // Areas 4 and 1: a fifth of the samples on the moved square.
    expect(Math.abs(onFar - 1000)).toBeLessThan(120);
    expect(s.areaM2).toBeCloseTo(5, 6);
  });

  it(
    'blends skin weights barycentrically and remaps bones',
    () => {
      const s = sampleSurfaces([square({ boneRemap: [5, 9] })], 2000, 5);
      for (let i = 0; i < s.count; i += 1) {
        const x = s.position[i * 3] ?? 0;
        const w = [0, 1, 2, 3].map((k) => s.skinWeight[i * 4 + k] ?? 0);
        expect(w.reduce((a, b) => a + b, 0)).toBeCloseTo(1, 5);
        // The weight on the right-hand bone (remapped to 9) equals x for this layout.
        let right = 0;
        for (let k = 0; k < 4; k += 1) if (s.skinIndex[i * 4 + k] === 9) right += w[k] ?? 0;
        expect(right).toBeCloseTo(x, 4);
        for (let k = 0; k < 4; k += 1)
          if ((w[k] ?? 0) > 0) expect([5, 9]).toContain(s.skinIndex[i * 4 + k]);
      }
    },
    SAMPLE_CHECKS_TIMEOUT_MS,
  );

  it('keeps only accepted texels and reports the kept fraction', () => {
    const s = sampleSurfaces([square({ keep: (u) => u < 0.25 })], 1000, 9);
    for (let i = 0; i < s.count; i += 1) expect(s.position[i * 3] ?? 1).toBeLessThan(0.25);
    expect(s.keptFraction).toBeGreaterThan(0.2);
    expect(s.keptFraction).toBeLessThan(0.3);
  });

  it('refuses a surface whose test rejects everything', () => {
    expect(() => sampleSurfaces([square({ keep: () => false })], 10, 1)).toThrow(/reject/);
  });
});

describe('blendSkin', () => {
  it('merges duplicate bones and keeps the four largest, renormalised', () => {
    const idx = new Uint16Array(4);
    const w = new Float32Array(4);
    blendSkin([1, 2, 3, 4, 1, 5, 6, 7], [0.3, 0.1, 0.05, 0.05, 0.3, 0.1, 0.06, 0.04], idx, w, 0);
    expect(idx[0]).toBe(1);
    expect(w[0]).toBeCloseTo(0.6 / 0.86, 5);
    expect(Array.from(w).reduce((a, b) => a + b, 0)).toBeCloseTo(1, 5);
    expect(Array.from(idx)).not.toContain(7);
  });
});

describe('skeletonSamples', () => {
  const j = (x: number, y: number, bone: number, parentBone: number): BindJoint => ({
    position: [x, y, 0],
    bone,
    parentBone,
  });
  it('dots each bone, binds own-child segments rigidly and blends the others', () => {
    const joints = new Map<string, BindJoint>([
      ['pelvis', j(0, 1, 1, 0)],
      ['thigh_l', j(0.1, 0.9, 2, 1)], // child of the pelvis
      ['calf_l', j(0.1, 0.5, 3, 2)],
      ['neck_01', j(0, 1.5, 4, 1)],
      ['upperarm_l', j(0.2, 1.45, 5, 9)], // not the neck's child
      ['head', j(0, 1.55, 6, 4)],
      ['crown', j(0, 1.7, 6, 4)],
    ]);
    const s = skeletonSamples(joints);
    let joint = 0;
    for (let i = 0; i < s.count; i += 1) {
      const a = s.skinIndex[i * 4] ?? -1;
      const b = s.skinIndex[i * 4 + 1] ?? -1;
      const wb = s.skinWeight[i * 4 + 1] ?? -1;
      if (s.size[i] === Math.fround(JOINT_DOT_M)) {
        joint += 1;
        expect(wb).toBe(0);
        continue;
      }
      expect(s.size[i]).toBe(Math.fround(BONE_DOT_M));
      const y = s.position[i * 3 + 1] ?? 0;
      // Thigh-to-calf dots: rigid to the thigh.
      if (a === 2) expect(wb).toBe(0);
      // Neck-to-shoulder dots: blended towards the shoulder's bone.
      if (a === 4 && b === 5) expect(wb).toBeGreaterThan(0);
      // Head-to-crown dots ride on the head bone.
      if (y > 1.55 + 1e-6 && a === 6) expect(wb).toBe(0);
    }
    // pelvis, thigh_l, calf_l, neck_01, upperarm_l and the derived head centre.
    expect(joint).toBe(6);
  });

  it('spaces the dots in metres whatever the bind space unit (packed, quantized files)', () => {
    const metres = new Map<string, BindJoint>([
      ['thigh_l', j(0.1, 0.9, 2, 1)],
      ['calf_l', j(0.1, 0.5, 3, 2)],
    ]);
    // The same leg in a quantized bind space of 0.1 mm a unit.
    const units = new Map(
      [...metres].map(([k, v]) => [
        k,
        { ...v, position: [v.position[0] * 1e4, v.position[1] * 1e4, 0] as const },
      ]),
    );
    const m = skeletonSamples(metres);
    const q = skeletonSamples(units, 1e-4);
    // 0.4 m at 14 mm: 29 steps, 28 dots between the joints, plus the two joint dots.
    expect(m.count).toBe(30);
    expect(q.count).toBe(m.count);
    expect(skeletonSamples(units).count).toBeGreaterThan(100 * m.count);
  });
});
