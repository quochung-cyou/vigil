import { describe, expect, it } from 'vitest';
import config from '../vite.config';
import { gzipAssets } from './gzipAssets';

/**
 * The site's gzip copies (recordings/*.json.gz, imported by tests as
 * `?inline`) and the GLBs are both assets. A later `assetsInclude` in the
 * config once replaced the spread gzip rule, and every `.gz?inline` import
 * failed to parse; the config keeps one list with both.
 */
describe('the build treats both gzip site copies and GLBs as assets', () => {
  it('keeps the gzip rule beside the GLB rule', () => {
    const include = [config.assetsInclude].flat();
    for (const pattern of [...gzipAssets.assetsInclude, '**/*.glb']) {
      expect(include).toContain(pattern);
    }
  });
});
