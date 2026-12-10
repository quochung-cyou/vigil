/**
 * How the tests import gzip recordings: as `?inline` assets, a base64 data URL
 * that src/test/fixtures.ts inflates (from public/ and from the repo's fixtures/
 * beside web/; vitest loads either). `.gz` is not one of Vite's asset types, so
 * without this the import is parsed as code. Shared by vite.config.ts and
 * vitest.audit.config.ts; the app itself imports no `.gz`.
 */
import type { UserConfig } from 'vite';

export const gzipAssets = { assetsInclude: ['**/*.gz'] } satisfies UserConfig;
