import { fileURLToPath, URL } from 'node:url';
import react from '@vitejs/plugin-react';
import { defineConfig } from 'vitest/config';
import { componentStatusPlugin } from './vite/componentStatus';
import { gzipAssets } from './vite/gzipAssets';

export default defineConfig({
  ...gzipAssets,
  // Relative asset paths: dist/ can be served from any host or sub-path. Routing
  // uses the URL hash, so deep links need no server rewrites.
  base: './',
  // componentStatus: the README's status table and the workspace's binaries, for the System page.
  plugins: [react(), componentStatusPlugin()],
  // GLBs are assets (the hardware CAD test inlines the published robot.glb); pages fetch them by URL.
  // The gzip site copies (vite/gzipAssets) stay assets too: one list, not one overriding the other.
  assetsInclude: [...gzipAssets.assetsInclude, '**/*.glb'],
  resolve: {
    alias: { '@': fileURLToPath(new URL('./src', import.meta.url)) },
  },
  build: {
    target: 'es2022',
    sourcemap: true,
    // three.js + postprocessing form one large, lazily loaded chunk for the 3D twin.
    chunkSizeWarningLimit: 1600,
  },
  test: {
    environment: 'node',
    include: ['src/**/*.test.ts', 'tools/**/*.test.mjs', 'vite/**/*.test.ts'],
  },
});
