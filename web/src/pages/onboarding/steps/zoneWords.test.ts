import { describe, expect, it } from 'vitest';
// The generated union's own text, so a kind added to the contract without words fails here.
// eslint-disable-next-line no-restricted-imports
import zoneKindTs from '../../../data/contract/generated/ZoneKind.ts?raw';
import { ADDABLE, kindWords, KINDS } from './zoneWords';

/** Every member of the generated ZoneKind union (vigil-contract layout.rs), read from its file. */
function generatedKinds(): string[] {
  const union = /export type ZoneKind = ([^;]+);/.exec(zoneKindTs)?.[1] ?? '';
  return [...union.matchAll(/"([A-Za-z]+)"/g)].map((m) => m[1] ?? '');
}

describe('zone wording', () => {
  it('has plain words for every zone kind the contract has', () => {
    const kinds = generatedKinds();
    expect(kinds.length).toBeGreaterThanOrEqual(4);
    for (const k of kinds) {
      const w = kindWords(k);
      expect(w?.name.trim(), `no wording for ${k}`).toBeTruthy();
      expect(w?.why.trim(), `no explanation for ${k}`).toBeTruthy();
    }
    expect([...KINDS].sort()).toEqual([...kinds].sort());
  });

  it('offers no keep-out zone, which the cloud refuses until the robot enforces it (N-32)', () => {
    expect(ADDABLE).not.toContain('KeepOut');
    expect(kindWords('KeepOut')).toEqual({
      name: 'Keep-out',
      why: 'Marks a place such as stairs or a shower step on the map.',
    });
  });

  it('states the bathroom-visit rule in plain words', () => {
    expect(kindWords('BathroomDoor')?.why).toBe(
      'Times how long a bathroom visit takes, so a long one calls staff.',
    );
  });

  it('carries no ledger id or internal note in any zone wording', () => {
    for (const k of KINDS) {
      const w = kindWords(k);
      for (const text of [w?.name ?? '', w?.why ?? '']) {
        expect(text, k).not.toMatch(/ledger|open gap|not accepted yet|\b[A-Z]-\d{2}\b/i);
      }
    }
  });
});
