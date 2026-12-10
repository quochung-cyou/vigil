import { describe, expect, it } from 'vitest';
import type { CommandView } from '@/data/contract';
import { commandLine } from './format';

const command = (
  outcome: CommandView['outcome'],
  expiresAt = '2026-11-12T02:15:00Z',
): CommandView => ({
  id: 'c1',
  action: 'Resolve',
  seq: 1,
  by: 'Mai',
  note: 'Back in bed',
  issuedAt: '2026-11-12T02:00:00Z',
  expiresAt,
  outcome,
  answeredAt: null,
});

describe('a staff command in words', () => {
  const now = Date.parse('2026-11-12T02:05:00Z');

  it('says it is on its way until the room node answers, and when it expired', () => {
    expect(commandLine(command(null), now)).toBe(
      'Resolve: sent to the room node, waiting for its answer',
    );
    expect(commandLine(command(null, '2026-11-12T02:01:00Z'), now)).toMatch(
      /^Resolve: sent .* ago and expired/,
    );
  });

  it("gives the node's reason as it gave it, and nothing once applied", () => {
    const reason = 'a fall is resolved with the post-fall checks (NICE QS86 statements 4-6)';
    expect(commandLine(command({ Rejected: { reason } }), now)).toBe(
      `Resolve refused by the room node: ${reason}`,
    );
    expect(commandLine(command({ Stale: { reason: 'no episode' } }), now)).toBe(
      'Resolve not delivered: no episode',
    );
    expect(commandLine(command('Applied'), now)).toBeNull();
  });
});
