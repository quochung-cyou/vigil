import { mkdirSync, mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';
import { startPreview } from './previewServer.mjs';

function build(text) {
  const root = mkdtempSync(join(tmpdir(), 'preview-'));
  mkdirSync(join(root, 'dist'));
  writeFileSync(join(root, 'dist/index.html'), `<!doctype html><title>${text}</title>`);
  return root;
}

/**
 * Correctness test, CPU-bound: measured up to 16.1 s at host load 280-318.
 *
 * Two servers started, fetched and closed: its time follows the host's load.
 * Measured 2026-11-15 at nice 19 with no timeout (min / median / max):
 * - 10 runs with two other test files, load 280-318: 2.2 / 6.9 / 16.1 s;
 * - 10 runs with three, load 160-166: 1.3 / 2.1 / 4.1 s;
 * - two full suite runs, load 275-277: 5.8 and 7.8 s.
 * It timed out at vitest's 5 s default in verifies (5.2 s and 5.4 s at
 * cce24f7 and 131a117). The limit is 3x the worst, 16.1 s, rounded up. Logs:
 * code/target-queue/out/web-slow-three-standalone.log, web-slow-four-standalone.log,
 * web-full-suite-1.log and -2.log.
 */
const TWO_SERVERS_TIMEOUT_MS = 50_000;

describe('preview server', () => {
  it(
    'takes a free port by default, so servers started together never collide',
    async () => {
      const [a, b] = await Promise.all([startPreview(build('a')), startPreview(build('b'))]);
      try {
        expect(a.port).toBeGreaterThan(0);
        expect(b.port).not.toBe(a.port);
        expect(a.url).toBe(`http://localhost:${a.port}/`);
        expect(await (await fetch(a.url)).text()).toContain('<title>a</title>');
        expect(await (await fetch(b.url)).text()).toContain('<title>b</title>');
      } finally {
        await Promise.all([a.close(), b.close()]);
      }
    },
    TWO_SERVERS_TIMEOUT_MS,
  );

  it('fails, rather than moving, when a fixed port is taken', async () => {
    const a = await startPreview(build('a'));
    try {
      await expect(startPreview(build('b'), a.port)).rejects.toThrow(/already in use/);
    } finally {
      await a.close();
    }
  });

  it('needs a build', async () => {
    const root = mkdtempSync(join(tmpdir(), 'preview-'));
    await expect(startPreview(root)).rejects.toThrow(/no build at/);
  });
});
