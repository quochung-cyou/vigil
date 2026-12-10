/**
 * The skeleton overlay of the site's own packed characters: the files store
 * quantized positions (gltfpack, about 0.1 mm a unit), so a dot spacing taken
 * in bind-space units instead of metres gives millions of dots a figure
 * (seen 2026-11-13: 3.03 M each, 0.12 GB of vertex buffers). Built exactly
 * as the site builds it (buildHumanRig, attachFigurePoints) from the files in
 * public/humans; textures are left out (no image decoder in the test), which
 * only changes which body samples an alpha mask would drop.
 */
import { Vector3 } from 'three';
import { describe, expect, it } from 'vitest';
import { buildHumanRig } from '@/scene/people/human/humanAssets';
import { type CharacterId } from '@/scene/people/human/humanManifest';
import { attachFigurePoints } from './bodyPointsBuild';
import { createBodyPointsMaterial, createSkeletonMaterial } from './bodyPointsMaterial';
import { loadLevels } from './packedHumans.fixture';
import { BONE_DOT_SPACING_M, JOINT_DOT_M } from './skeletonSamples';

/**
 * Correctness test, CPU-bound: measured up to 22.5 s at host load 280-318.
 *
 * Each case decodes three packed levels and builds the rig and its points:
 * CPU work, so its time follows the host's load. The first case also pays the
 * decoder's start-up. Measured 2026-11-15 at nice 19 with no timeout
 * (min / median / max, resident_female then caregiver):
 * - 10 runs with two other test files, load 280-318: 3.3 / 14.4 / 22.5 s and
 *   0.9 / 4.9 / 11.8 s;
 * - 10 runs with three, load 160-166: 1.6 / 3.1 / 6.4 s and 1.0 / 2.6 / 3.1 s;
 * - two full suite runs, load 275-277: 11.0 and 11.8 s, 7.4 and 7.8 s.
 * resident_female timed out at vitest's 5 s default in verifies at load 209-250,
 * and in the 8c69401 deploy gate at 6.38 s (the file took 8.6 s).
 * The limit is 3x the worst, 22.5 s, rounded up. Logs:
 * code/target-queue/out/web-slow-three-standalone.log, web-slow-four-standalone.log,
 * web-full-suite-1.log and -2.log.
 */
const PACKED_FIGURE_TIMEOUT_MS = 70_000;

describe('skeleton overlay of the packed characters', () => {
  // A resident and a carer, at the floor's three levels on one rig (as the care home carries them).
  for (const character of ['resident_female', 'caregiver'] as CharacterId[]) {
    it(
      `${character}: hundreds of dots, ${BONE_DOT_SPACING_M * 1000} mm apart along the bones`,
      async () => {
        const rig = buildHumanRig(await loadLevels(character));
        rig.root.updateMatrixWorld(true);
        const body = createBodyPointsMaterial('#7c6cff', 1.4);
        const skeleton = createSkeletonMaterial('#ff9f7a', '#fff3ea');
        const points = attachFigurePoints(rig.root, rig.root, body, skeleton);
        if (!points) throw new Error('no points attached');
        const sk = points.skeleton;
        const pos = sk.geometry.getAttribute('position');
        const size = sk.geometry.getAttribute('aSize');
        // About 4 m of bones at 14 mm plus 15 joints: some 300 dots.
        expect(pos.count).toBeGreaterThan(150);
        expect(pos.count).toBeLessThan(1500);
        // Neighbouring line dots, skinned in the rest pose, are the spacing apart in world metres.
        sk.skeleton.update();
        const a = new Vector3();
        const b = new Vector3();
        const gaps: number[] = [];
        for (let i = 1; i < pos.count; i += 1) {
          if (size.getX(i) >= JOINT_DOT_M || size.getX(i - 1) >= JOINT_DOT_M) continue;
          sk.getVertexPosition(i - 1, a).applyMatrix4(sk.matrixWorld);
          sk.getVertexPosition(i, b).applyMatrix4(sk.matrixWorld);
          gaps.push(a.distanceTo(b));
        }
        gaps.sort((x, y) => x - y);
        const median = gaps[Math.floor(gaps.length / 2)] ?? 0;
        expect(median).toBeGreaterThan(BONE_DOT_SPACING_M * 0.7);
        expect(median).toBeLessThan(BONE_DOT_SPACING_M * 1.3);
        points.release();
        body.dispose();
        skeleton.dispose();
      },
      PACKED_FIGURE_TIMEOUT_MS,
    );
  }
});
