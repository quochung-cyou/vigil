/**
 * points_check in node, in the gate's web tests (and verify_patch's): every
 * figure the site draws in Points mode (each character's LOD0 and LOD1, and
 * its three levels on one rig) is built from the published, packed files as
 * the site builds it, posed in two clips, and its body points and skeleton
 * dots are CPU-skinned and measured against the posed mesh (pointsCheck,
 * POINTS_LIMITS). The packed humans store interleaved, quantized vertex data:
 * read as storage, every figure's points fell up to 200 mm off it from
 * 2026-11-12 (5b72e8b) to -14, drawn as 28 px blobs, and nothing failed,
 * because points_check.mjs (the same check in a browser) was not in the gate.
 */
import { describe, expect, it } from 'vitest';
import { loadLevels } from './packedHumans.fixture';
import { checkClips, checkLevels, judgeFigure, pointSets, POINTS_OPEN } from './pointsCheck';

describe('body points on the posed figures (the published humans)', () => {
  /** POINTS_OPEN entries some figure was still over the limits for. */
  const stillOpen = new Set<string>();
  for (const set of pointSets()) {
    it(
      set.name,
      async () => {
        const results = checkLevels(
          await loadLevels(set.character, set.lods),
          checkClips(set.character),
          1.3,
        );
        expect(results).toHaveLength(2);
        for (const r of results) {
          const { verdict, reasons } = judgeFigure(set.character, r);
          if (verdict === 'open') stillOpen.add(`${set.character} ${r.clip}`);
          expect(verdict === 'fail' ? reasons : [], `${set.name} ${r.rig} ${r.clip}`).toEqual([]);
        }
      },
      120_000,
    );
  }

  // Runs after the figures (tests in a file run in order): an open entry no figure needs is stale.
  it('every POINTS_OPEN entry is still over the limits somewhere', () => {
    expect([...stillOpen].sort()).toEqual(Object.keys(POINTS_OPEN).sort());
  });
});
