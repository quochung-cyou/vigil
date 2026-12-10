/**
 * Map CPU-profile frames of a production build back to the sources, so
 * `perf_probe --profile` names the app's functions (and files) without the
 * dev server's development React: the build's own `.js.map` files (vite
 * `build.sourcemap`), read with @jridgewell/trace-mapping (vitest's and
 * vite's own dependency). A frame of a bundle without a map stays as it is.
 */
import { readFile } from 'node:fs/promises';
import { basename, join } from 'node:path';

/** "src/…" or "node_modules/<pkg>/…" of a source path in a map (shortest readable form). */
export function sourceLabel(source) {
  const s = String(source ?? '');
  const m = /(?:^|\/)(src\/.+|node_modules\/.+)$/.exec(s);
  return m ? m[1].replace(/^node_modules\/(\.vite\/deps\/)?/, 'node_modules/') : s;
}

/**
 * A resolver for frames whose script URL is a file under `dist/assets/`:
 * returns `resolve(callFrame) -> { name, source, line } | null`. The maps are
 * loaded once, before the profile is read (`await load(urls)`).
 */
export async function buildResolver(distDir) {
  let TraceMap;
  let originalPositionFor;
  try {
    ({ TraceMap, originalPositionFor } = await import('@jridgewell/trace-mapping'));
  } catch {
    return { load: async () => {}, resolve: () => null, available: false };
  }
  const maps = new Map();
  const load = async (urls) => {
    for (const url of new Set(urls)) {
      const file = basename(String(url).replace(/\?.*$/, ''));
      if (!file.endsWith('.js') || maps.has(file)) continue;
      try {
        maps.set(
          file,
          new TraceMap(await readFile(join(distDir, 'assets', `${file}.map`), 'utf8')),
        );
      } catch {
        maps.set(file, null);
      }
    }
  };
  const resolve = (f) => {
    const map = maps.get(basename(String(f.url ?? '').replace(/\?.*$/, '')));
    if (!map || f.lineNumber < 0) return null;
    const pos = originalPositionFor(map, { line: f.lineNumber + 1, column: f.columnNumber });
    if (!pos.source) return null;
    return { name: pos.name, source: sourceLabel(pos.source), line: pos.line };
  };
  return { load, resolve, available: true };
}
