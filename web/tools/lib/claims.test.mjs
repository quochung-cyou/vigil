import { mkdirSync, mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';
import {
  evidenceResolves,
  pageFindings,
  qnxRunsWithoutQemu,
  routesOf,
  walkerDeliveryWithoutNotice,
} from './claims.mjs';

function tree() {
  const root = mkdtempSync(join(tmpdir(), 'claims-'));
  mkdirSync(join(root, 'docs'));
  writeFileSync(join(root, 'docs/QNX.md'), '# QNX\n\n## Closed loop on QNX\n\ntext\n');
  writeFileSync(join(root, 'docs/run.json'), JSON.stringify({ calls: { timestamps: [1, 2] } }));
  return root;
}

describe('claims registry', () => {
  it('lists every route segment once, plus the root', () => {
    const src = "{ path: 'twin/:episodeId?' }, { path: 'ward' }, { path: '*' }, { path: '/' }";
    expect(routesOf(src)).toEqual(['/', '/twin', '/ward']);
  });

  it('resolves files, JSON key paths and Markdown anchors', () => {
    const root = tree();
    expect(evidenceResolves(root, 'docs/QNX.md')).toBe(true);
    expect(evidenceResolves(root, 'docs/QNX.md#closed-loop-on-qnx')).toBe(true);
    expect(evidenceResolves(root, 'docs/QNX.md#open-loop')).toBe(false);
    expect(evidenceResolves(root, 'docs/run.json#calls.timestamps')).toBe(true);
    expect(evidenceResolves(root, 'docs/run.json#calls.rates')).toBe(false);
    expect(evidenceResolves(root, 'docs/missing.md')).toBe(false);
  });

  it('flags unregistered capability claims and hardware labels off the Hardware page', () => {
    const root = tree();
    const text = 'Robot with the resident, two-way audio open. Measured rate 10/s. DOMED SHELL';
    const ids = pageFindings('/twin', text, [], root).map((f) => `${f.id}:${f.key}`);
    expect(ids).toEqual([
      'M-10:/twin:two-way audio',
      'D-04:/twin:measured rate',
      'C-21:/twin:DOMED SHELL',
    ]);
    expect(pageFindings('/hardware', 'DOMED SHELL', [], root)).toEqual([]);
  });

  it('flags the claims audit phrases (REAL-01) like the others', () => {
    const root = tree();
    const text =
      'Raspberry Pi 5 running QNX 8.0, all simulated with real physics, as the room node saw it.';
    const keys = pageFindings('/system', text, [], root).map((f) => `${f.id}:${f.key}`);
    expect(keys).toEqual([
      'REAL-01:/system:real physics',
      'REAL-01:/system:running qnx',
      'REAL-01:/system:as the room node saw it',
      // The key keeps the sentence's first 80 characters.
      'REAL-01:/system:qnx-run:Raspberry Pi 5 running QNX 8.0, all simulated with real physics, as the room nod',
    ]);
  });

  it('asks every QNX run claim to name QEMU, and ignores negated ones', () => {
    expect(qnxRunsWithoutQemu('Ran on QNX 8.0 (QEMU). Built; run on Linux only.')).toEqual([]);
    expect(qnxRunsWithoutQemu('built; run as QNX 8.0 processes in QEMU (TCG, emulated)')).toEqual(
      [],
    );
    expect(
      qnxRunsWithoutQemu('not yet run on QNX. Neither has run on QNX; never ran on QNX'),
    ).toEqual([]);
    expect(
      qnxRunsWithoutQemu('The care rules ran on QNX (open loop).\nThe radar runs on QNX 8.0.'),
    ).toEqual(['The care rules ran on QNX (open loop).', 'The radar runs on QNX 8.0.']);
  });

  it('asks a page that says the robot delivers the walker to show the descope notice', () => {
    const text = 'Bringing the walker (descoped). Aid delivered (descoped). Robot arrived.';
    expect(walkerDeliveryWithoutNotice(text)).toEqual([
      'Bringing the walker (descoped).',
      'Aid delivered (descoped).',
    ]);
    const withNotice = `${text}\nwalker delivery descoped on 2026-11-15; this recording predates it`;
    expect(walkerDeliveryWithoutNotice(withNotice)).toEqual([]);
    // Not delivery: the care alert, walking without the aid, the robot's fall response.
    expect(
      walkerDeliveryWithoutNotice(
        'Aid out of reach. Walking without aid. Robot going to the resident. Docked.',
      ),
    ).toEqual([]);
    const keys = pageFindings('/twin', 'The robot brings the walking aid.', [], tree()).map(
      (f) => `${f.id}:${f.key}`,
    );
    expect(keys).toEqual(['REAL-01:/twin:walker-delivery:The robot brings the walking aid.']);
  });

  it('flags a page that says confirming the map signs off its furniture or places (N-35)', () => {
    const root = tree();
    const claim = 'This map is right: it signs off the furniture and signs off the care places.';
    expect(pageFindings('/onboarding', claim, [], root).map((f) => f.id)).toEqual(['N-35', 'N-35']);
    const honest =
      'Confirming signs off these zones only. The rooms and furniture the map records are signed off separately by the manager, and the robot’s care places are entered by staff, in the full checklist.';
    expect(pageFindings('/onboarding', honest, [], root)).toEqual([]);
  });

  it('accepts a registered claim only while its evidence resolves', () => {
    const root = tree();
    const ok = [
      { route: '/system', phrase: 'measured rate', evidence: 'docs/run.json#calls.timestamps' },
    ];
    expect(pageFindings('/system', 'a measured rate', ok, root)).toEqual([]);
    const broken = [
      { route: '/system', phrase: 'measured rate', evidence: 'docs/run.json#calls.rates' },
    ];
    expect(pageFindings('/system', 'a measured rate', broken, root)[0]?.message).toMatch(
      /does not resolve/,
    );
  });
});
