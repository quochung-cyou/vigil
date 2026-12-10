/**
 * The audit tests: the site's logic run over the data it actually ships
 * (public/), named by ledger id ("[A-01] ..."). Separate from `vitest run`
 * because known open findings fail here by design; tools/gate.sh feeds the
 * results through the ratchet (docs/audit/2026-11-12/open.json).
 *
 *   npx vitest run --config vitest.audit.config.ts
 */
import { fileURLToPath, URL } from 'node:url';
import { defineConfig } from 'vitest/config';
import { gzipAssets } from './vite/gzipAssets';

export default defineConfig({
  ...gzipAssets,
  resolve: {
    alias: { '@': fileURLToPath(new URL('./src', import.meta.url)) },
  },
  test: {
    environment: 'node',
    include: ['audit/**/*.audit.ts'],
  },
});
