import { describe, expect, it } from 'vitest';
import { WALL_CLOCK_CASES as cases } from '@/data/contract';
import { formatRecordingClock, nightClock, recordingDateTime } from './format';

// The contract's examples (vigil_contract::calendar::wall_clock_cases, written
// by `cargo test -p vigil-contract`): the web dates and labels recording times
// exactly as the engine, the cloud and the room node's insights do.
describe('the run calendar', () => {
  it('dates every example as the contract does', () => {
    expect(cases.length).toBeGreaterThanOrEqual(8);
    for (const c of cases) {
      expect(recordingDateTime(c.date, c.startClockS, c.t)).toBe(c.wall);
    }
  });

  it('labels the same time of day as the dated wall time', () => {
    for (const c of cases) {
      expect(formatRecordingClock(c.startClockS, c.t)).toBe(c.wall.slice(11, 19));
    }
  });

  it('counts a night from its evening and refuses impossible dates', () => {
    expect(nightClock(2 * 3600)).toBe(26 * 3600);
    expect(nightClock(19 * 3600)).toBe(19 * 3600);
    expect(() => recordingDateTime('2026-11-31', 0, 0)).toThrow();
    expect(() => recordingDateTime('2026/11/11', 0, 0)).toThrow();
  });
});
