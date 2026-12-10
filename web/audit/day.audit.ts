/** The Day ring and bar over the shipped day.json. */
import { describe, expect, it } from 'vitest';
import type { DayRecording } from '@/data/contract';
import { dayArcs } from '@/scene/day/ringModel';
import { publicJson } from './publicData';

describe('Day ring over the shipped day.json', () => {
  it('[A-01] every LyingOnFloor span shows up as a floor arc', async () => {
    const day = await publicJson<DayRecording>('recordings/day.json');
    const missing: string[] = [];
    for (const r of day.residents) {
      const arcs = dayArcs(r.timeline);
      for (const s of r.timeline) {
        if (s.state !== 'LyingOnFloor') continue;
        const drawn = arcs.some(
          (a) => a.activity === 'floor' && a.startS < s.endS && a.endS > s.startS,
        );
        if (!drawn) missing.push(`${r.info.id} ${s.startS.toFixed(0)}-${s.endS.toFixed(0)} s`);
      }
    }
    expect(missing).toEqual([]);
  });
});
