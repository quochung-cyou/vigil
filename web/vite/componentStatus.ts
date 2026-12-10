/**
 * Build-time state of the product's components, as `virtual:component-status`:
 * the README's status table (one row per area: its status text and the crates
 * that implement it) and which crate builds each binary of the workspace
 * (code/crates/<crate>/src/bin/<binary>.rs, or the crate's own main). The
 * System page combines it with the QNX evidence to say, per process, whether
 * it ran on QNX, is built but has run on Linux only, or is still planned.
 * Nothing is typed by hand: a README row or a new crate changes the page.
 */
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { basename, dirname, join, resolve } from 'node:path';
import type { Plugin } from 'vite';

/** The repository root: the nearest ancestor of `start` with code/crates. */
export function repoRoot(start: string): string | null {
  let d = resolve(start);
  for (;;) {
    if (existsSync(join(d, 'code', 'crates'))) return d;
    const up = dirname(d);
    if (up === d) return null;
    d = up;
  }
}

export interface StatusRow {
  area: string;
  status: string;
  crates: string[];
}

export interface ComponentStatus {
  /** False when the build tree has no README with a status table. */
  checked: boolean;
  rows: StatusRow[];
  /** Binary name → the crate that builds it. */
  binaries: Record<string, string>;
  /** Every crate directory of the workspace. */
  crates: string[];
}

/** The rows of the README's "## Status" table: | area | status | `crate`, `crate` |. */
export function parseStatusTable(readme: string): StatusRow[] {
  const start = readme.search(/^## Status\s*$/m);
  if (start < 0) return [];
  const rest = readme.slice(start).split('\n').slice(1);
  const end = rest.findIndex((l) => /^## /.test(l));
  const lines = (end < 0 ? rest : rest.slice(0, end)).filter((l) => l.trim().startsWith('|'));
  const rows: StatusRow[] = [];
  for (const line of lines) {
    const cells = line
      .trim()
      .replace(/^\||\|$/g, '')
      .split('|')
      .map((c) => c.trim());
    if (cells.length < 3) continue;
    const [area = '', status = '', crateCell = ''] = cells;
    if (/^-+$/.test(area) || area === 'area') continue;
    const crates = [...crateCell.matchAll(/`([a-z0-9-]+)`/g)].map((m) => m[1] as string);
    rows.push({ area, status, crates });
  }
  return rows;
}

/** Binary → crate for a workspace at `crates` (code/crates). */
export function workspaceBinaries(crates: string): { binaries: Record<string, string>; crates: string[] } {
  const binaries: Record<string, string> = {};
  const names = existsSync(crates)
    ? readdirSync(crates, { withFileTypes: true })
        .filter((d) => d.isDirectory() && existsSync(join(crates, d.name, 'Cargo.toml')))
        .map((d) => d.name)
        .sort()
    : [];
  for (const crate of names) {
    if (existsSync(join(crates, crate, 'src', 'main.rs'))) binaries[crate] = crate;
    const bin = join(crates, crate, 'src', 'bin');
    if (!existsSync(bin)) continue;
    for (const f of readdirSync(bin)) if (f.endsWith('.rs')) binaries[basename(f, '.rs')] = crate;
  }
  return { binaries, crates: names };
}

export function componentStatus(webRoot: string, root = repoRoot(webRoot)): ComponentStatus {
  const readme = root ? join(root, 'README.md') : null;
  if (!root || !readme || !existsSync(readme)) return { checked: false, rows: [], binaries: {}, crates: [] };
  const rows = parseStatusTable(readFileSync(readme, 'utf8'));
  return { checked: rows.length > 0, rows, ...workspaceBinaries(join(root, 'code', 'crates')) };
}

export function componentStatusPlugin(): Plugin {
  const id = 'virtual:component-status';
  const resolved = `\0${id}`;
  let webRoot = process.cwd();
  return {
    name: 'vigil-component-status',
    configResolved(config) {
      webRoot = config.root;
    },
    resolveId(source) {
      return source === id ? resolved : null;
    },
    load(loaded) {
      return loaded === resolved ? `export default ${JSON.stringify(componentStatus(webRoot))};` : null;
    },
  };
}
