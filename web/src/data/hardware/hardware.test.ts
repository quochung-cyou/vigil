import { describe, expect, it } from 'vitest';
import manifestText from '../../../public/hardware/manifest.json?raw';
import robotText from '../../../public/hardware/robot.json?raw';
import wingUrl from '../../../public/recordings/wing_night.json.gz?inline';
import nightUrl from '../../../../fixtures/recordings/wing_night_apt-1.json.gz?inline';
import type { RobotSpec } from '@/data/contract';
import { jsonAsset } from '@/test/fixtures';
import { parseManifest, specMismatches, verifiedHardware } from './hardwareExport';

describe('the shipped hardware export', () => {
  it('is the file its manifest describes (sha256)', async () => {
    const hw = await verifiedHardware(
      robotText,
      parseManifest(JSON.parse(manifestText) as unknown),
    );
    expect(hw.robotName).toBe('Vigil care robot');
    expect(hw.geometry.casters).toHaveLength(4);
  });

  it('rejects a file that is not the manifest one', async () => {
    const manifest = parseManifest(JSON.parse(manifestText) as unknown);
    await expect(verifiedHardware(`${robotText} `, manifest)).rejects.toThrow(/sha256/);
  });

  /**
   * It gunzips and parses two whole recordings (apartment 1's night and the
   * wing's night), so its time follows the host's load: 1.3 s with its file
   * alone, 2.4-4.6 s in three full parallel suite runs (load average about
   * 100, 2026-11-13), and once past vitest's 5 s default. The limit is 4x
   * the worst full-suite time measured, 4.64 s, rounded up to the second.
   */
  const RECORDINGS_TIMEOUT_MS = 19_000;

  it(
    'is the robot every shipped recording carries',
    async () => {
      const hw = await verifiedHardware(
        robotText,
        parseManifest(JSON.parse(manifestText) as unknown),
      );
      for (const [name, url] of [
        ["apartment 1's night", nightUrl],
        ["the wing's night", wingUrl],
      ] as const) {
        const { robot } = await jsonAsset<{ robot: RobotSpec }>(url);
        expect(specMismatches(robot, hw.geometry), name).toEqual([]);
      }
    },
    RECORDINGS_TIMEOUT_MS,
  );
});
