/** Light runtime validation of a `DayRecording` (the 24-hour ward day). */
import { CONTRACT_VERSION, type DayRecording } from '@/data/contract';

type Json = Record<string, unknown>;
const isObj = (v: unknown): v is Json => typeof v === 'object' && v !== null && !Array.isArray(v);

function need(cond: boolean, what: string): void {
  if (!cond) throw new Error(`Day recording is not valid: ${what}.`);
}

export function parseDay(data: unknown): DayRecording {
  need(isObj(data), 'the file is not a JSON object');
  const d = data as Json;
  need(isObj(d.meta), '"meta" is missing');
  const meta = d.meta as Json;
  const version = meta.contractVersion;
  if (version !== CONTRACT_VERSION) {
    throw new Error(
      `Day recording uses contract version ${String(version)}, this site understands version ${CONTRACT_VERSION}.`,
    );
  }
  need(
    typeof meta.startClockS === 'number' && typeof meta.endClockS === 'number',
    'meta clock range is missing',
  );
  need(isObj(d.layout), '"layout" is missing');
  for (const key of ['rooms', 'residents', 'visits', 'robot', 'episodes']) {
    need(Array.isArray(d[key]), `"${key}" is missing or not a list`);
  }
  (d.residents as unknown[]).forEach((r, i) => {
    need(isObj(r) && isObj(r.info) && Array.isArray(r.timeline), `residents[${i}] is incomplete`);
  });
  const day = data as DayRecording;
  return {
    ...day,
    residents: day.residents.map((r) => ({
      ...r,
      timeline: [...r.timeline].sort((a, b) => a.startS - b.startS),
    })),
    visits: [...day.visits].sort((a, b) => a.startS - b.startS),
    robot: [...day.robot].sort((a, b) => a.startS - b.startS),
  };
}
