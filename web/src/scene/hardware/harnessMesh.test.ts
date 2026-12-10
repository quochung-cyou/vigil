import { describe, expect, it } from 'vitest';
import type { AsmCable, CableSection } from '@/data/contract';
import { HarnessGeometry, ROUND_SIDES } from './harnessMesh';

function cable(id: string, section: CableSection, n: number): AsmCable {
  return {
    id,
    section,
    colour: '#ff0000',
    route: Array.from({ length: n }, (_, i) => ({ body: 'base', posM: [i * 0.01, 0, 0] })),
  } as unknown as AsmCable;
}

function straight(n: number): Float32Array {
  const p = new Float32Array(n * 3);
  for (let i = 0; i < n; i++) p[i * 3] = i * 0.01;
  return p;
}

describe('HarnessGeometry', () => {
  it('sweeps a round cable at its radius and a flat one at its width and thickness', () => {
    const round = cable('r', { type: 'round', diameterM: 0.004 }, 4);
    const flat = cable('f', { type: 'flat', widthM: 0.016, thicknessM: 0.0002 }, 3);
    const h = new HarnessGeometry([round, flat]);
    h.write(0, straight(4), 4);
    h.write(1, straight(3), 3);
    const pos = h.geometry.getAttribute('position');
    const s0 = h.spans[0];
    const s1 = h.spans[1];
    expect(s0?.ring).toBe(ROUND_SIDES);
    for (let v = s0?.vStart ?? 0; v < (s0?.vStart ?? 0) + 4 * ROUND_SIDES; v++) {
      expect(Math.hypot(pos.getY(v), pos.getZ(v))).toBeCloseTo(0.002, 6);
    }
    for (let v = s1?.vStart ?? 0; v < (s1?.vStart ?? 0) + 3 * 4; v++) {
      // Across (horizontal, y) half the width; up (z) half the thickness.
      expect(Math.abs(pos.getY(v))).toBeCloseTo(0.008, 6);
      expect(Math.abs(pos.getZ(v))).toBeCloseTo(0.0001, 7);
    }
    h.dispose();
  });

  it('maps every triangle back to its own cable', () => {
    const a = cable('a', { type: 'round', diameterM: 0.003 }, 5);
    const b = cable('b', { type: 'round', diameterM: 0.003 }, 2);
    const h = new HarnessGeometry([a, b]);
    const [sa, sb] = h.spans;
    expect(h.cableAt(0)).toBe(0);
    expect(h.cableAt((sa?.tCount ?? 0) - 1)).toBe(0);
    expect(h.cableAt(sb?.tStart ?? 0)).toBe(1);
    expect(h.cableAt((sb?.tStart ?? 0) + (sb?.tCount ?? 0))).toBe(-1);
    h.dispose();
  });
});
