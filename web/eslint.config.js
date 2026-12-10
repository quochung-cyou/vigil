// @ts-check
import js from '@eslint/js';
import prettier from 'eslint-config-prettier';
import { defineConfig, globalIgnores } from 'eslint/config';
import reactHooks from 'eslint-plugin-react-hooks';
import { reactRefresh } from 'eslint-plugin-react-refresh';
import globals from 'globals';
import tseslint from 'typescript-eslint';

export default defineConfig([
  // Generated contract types are owned by the Rust crate (ts-rs); never lint or edit them.
  globalIgnores(['dist', 'screenshots', 'node_modules', 'src/data/contract/generated']),

  {
    files: ['src/**/*.{ts,tsx}', 'vite.config.ts', 'audit/**/*.ts', 'vitest.audit.config.ts'],
    extends: [
      js.configs.recommended,
      tseslint.configs.recommendedTypeChecked,
      reactHooks.configs.flat['recommended-latest'],
      reactRefresh.configs.vite(),
    ],
    languageOptions: {
      ecmaVersion: 2023,
      globals: globals.browser,
      parserOptions: { projectService: true, tsconfigRootDir: import.meta.dirname },
    },
    rules: {
      '@typescript-eslint/no-explicit-any': 'error',
      '@typescript-eslint/consistent-type-imports': ['error', { fixStyle: 'inline-type-imports' }],
      '@typescript-eslint/no-unused-vars': ['error', { argsIgnorePattern: '^_' }],
      '@typescript-eslint/switch-exhaustiveness-check': 'error',
      '@typescript-eslint/no-non-null-assertion': 'error',
      '@typescript-eslint/prefer-readonly': 'error',
      'no-restricted-imports': [
        'error',
        {
          paths: [
            {
              name: '@react-three/drei',
              importNames: ['Line'],
              message:
                "drei's Line disposes its material whenever its points change (a shader recompile per update). Use FatLine / DynamicFatLine from '@/scene/parts/lines'.",
            },
          ],
          patterns: [
            {
              group: ['**/contract/generated/*'],
              message: 'Import contract types from "@/data/contract" instead.',
            },
          ],
        },
      ],
      eqeqeq: ['error', 'always'],
      'no-console': ['error', { allow: ['warn', 'error'] }],
    },
  },

  // The contract barrel is the one module allowed to reach into generated/.
  {
    files: ['src/data/contract/index.ts'],
    rules: { 'no-restricted-imports': 'off' },
  },

  // react-three-fiber updates three.js objects imperatively by design (inside
  // useFrame, on memoised geometries and materials). The React Compiler's
  // immutability rule assumes plain React state, so it is off for scene code only.
  {
    files: ['src/scene/**/*.{ts,tsx}'],
    rules: { 'react-hooks/immutability': 'off' },
  },

  // Tests may use non-null assertions on fixtures they just built.
  {
    files: ['src/**/*.test.ts'],
    rules: { '@typescript-eslint/no-non-null-assertion': 'off' },
  },

  // The audit tests read the shipped data from disk (node), not through the browser.
  {
    files: ['audit/**/*.ts', 'vitest.audit.config.ts'],
    languageOptions: { globals: globals.node },
  },

  // Product views never fall back to the simulator's truth when nothing was detected
  // (audit B-16): `segmentAt(detected, t) ?? segmentAt(truth, t)` shows truth as if seen.
  {
    files: ['src/pages/**/*.{ts,tsx}', 'src/dashboard/**/*.{ts,tsx}', 'src/scene/**/*.{ts,tsx}'],
    ignores: ['src/**/*.test.ts'],
    rules: {
      'no-restricted-syntax': [
        'error',
        {
          selector: "LogicalExpression[operator='??'][right.callee.name='segmentAt'][right.arguments.0.name=/truth/i]",
          message:
            'A product view must not fall back to simulator truth; show that nothing was detected (audit B-16).',
        },
      ],
    },
  },

  {
    files: ['tools/**/*.mjs', 'eslint.config.js'],
    extends: [js.configs.recommended],
    languageOptions: { ecmaVersion: 2023, sourceType: 'module', globals: globals.node },
  },

  // Probe and check tools ship functions that Playwright evaluates inside the page.
  {
    files: [
      'tools/perf_probe.mjs',
      'tools/camera_check.mjs',
      'tools/probe_claims.mjs',
      'tools/probe_layout.mjs',
      'tools/points_check.mjs',
      'tools/lib/probe*.mjs',
      'tools/lib/cameraCheck.mjs',
    ],
    languageOptions: { globals: { ...globals.node, ...globals.browser } },
  },

  prettier,
]);
