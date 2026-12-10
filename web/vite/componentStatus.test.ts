import { mkdirSync, mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';
import { componentStatus, parseStatusTable, repoRoot, workspaceBinaries } from './componentStatus';

const README = [
  '# Vigil',
  '',
  '## Status',
  '',
  '| area | status | crates |',
  '|---|---|---|',
  '| Radar | built; ran on QNX 8.0 | `vigil-radar`, `vigil-dsp` |',
  '| Accelerator path | planned | none yet |',
  '',
  '## Layout',
  '| path | what |',
  '|---|---|',
  '| `code/` | the workspace |',
].join('\n');

describe('component status at build time', () => {
  it("reads only the status table, with each row's crates", () => {
    expect(parseStatusTable(README)).toEqual([
      { area: 'Radar', status: 'built; ran on QNX 8.0', crates: ['vigil-radar', 'vigil-dsp'] },
      { area: 'Accelerator path', status: 'planned', crates: [] },
    ]);
    expect(parseStatusTable('# no table')).toEqual([]);
  });

  it('maps every binary to the crate that builds it', () => {
    const root = mkdtempSync(join(tmpdir(), 'status-'));
    const crates = join(root, 'code', 'crates');
    const layout: Record<string, string[]> = {
      'vigil-nodes': ['src/bin/gateway.rs', 'src/bin/care-node.rs', 'src/lib.rs'],
      'vigil-supervisor': ['src/main.rs'],
    };
    for (const [crate, files] of Object.entries(layout)) {
      for (const f of ['Cargo.toml', ...files]) {
        mkdirSync(join(crates, crate, f, '..'), { recursive: true });
        writeFileSync(join(crates, crate, f), '');
      }
    }
    expect(workspaceBinaries(crates)).toEqual({
      binaries: { 'care-node': 'vigil-nodes', gateway: 'vigil-nodes', 'vigil-supervisor': 'vigil-supervisor' },
      crates: ['vigil-nodes', 'vigil-supervisor'],
    });
    mkdirSync(join(root, 'web'));
    writeFileSync(join(root, 'README.md'), README);
    const s = componentStatus(join(root, 'web'));
    expect(s.checked).toBe(true);
    expect(s.rows).toHaveLength(2);
  });

  it('reads this repository: the room node and robot crates have a status row', () => {
    const s = componentStatus(join(__dirname, '..'));
    expect(s.checked).toBe(true);
    for (const crate of ['vigil-radar', 'vigil-care', 'vigil-nodes', 'vigil-supervisor', 'vigil-ecall', 'vigil-audio'])
      expect(s.rows.some((r) => r.crates.includes(crate))).toBe(true);
    expect(s.binaries.gateway).toBe('vigil-nodes');
    expect(s.binaries['ecall-node']).toBe('vigil-ecall');
  });

  it('finds the repository root above web/ and says so when there is none', () => {
    const root = mkdtempSync(join(tmpdir(), 'root-'));
    mkdirSync(join(root, 'code', 'crates'), { recursive: true });
    mkdirSync(join(root, 'web', 'public'), { recursive: true });
    expect(repoRoot(join(root, 'web', 'public'))).toBe(root);
    expect(repoRoot(mkdtempSync(join(tmpdir(), 'lone-')))).toBeNull();
  });
});
