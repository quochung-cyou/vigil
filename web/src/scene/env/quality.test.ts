import { describe, expect, it } from 'vitest';
import { QUALITY_TIERS } from '@/data/store/viewStore';
import { QUALITY_SETTINGS } from './quality';

describe('QUALITY_SETTINGS', () => {
  it('defines every tier', () => {
    expect(Object.keys(QUALITY_SETTINGS).sort()).toEqual([...QUALITY_TIERS].sort());
  });

  it('never does more work in a lower tier', () => {
    for (let i = 1; i < QUALITY_TIERS.length; i += 1) {
      const up = QUALITY_SETTINGS[QUALITY_TIERS[i - 1]!];
      const down = QUALITY_SETTINGS[QUALITY_TIERS[i]!];
      expect(down.maxDpr).toBeLessThanOrEqual(up.maxDpr);
      for (const flag of ['ao', 'bloom', 'grain'] as const) {
        expect(down[flag] && !up[flag]).toBe(false);
      }
    }
  });

  it('bottoms out at one pixel per CSS pixel', () => {
    expect(QUALITY_SETTINGS.low.maxDpr).toBe(1);
  });
});
