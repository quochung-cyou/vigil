/**
 * Runtime validation of a WingRecording file (the care-home wing night
 * written by vigil-wing). Same light checks as an episode recording: the
 * contract version, every top-level section, frames in time order; events
 * and breathing samples are sorted by time.
 */
import type { WingEvent, WingRecording } from '@/data/contract';
import {
  byTime,
  invalid,
  isObject,
  requireArray,
  requireContractVersion,
  requireNumber,
  requireObject,
  requireTimed,
} from '@/data/feeds/jsonChecks';
import { isSortedByTime } from '@/data/timeline/frameIndex';

const SECTIONS = ['spaces', 'apartments', 'residents', 'staff', 'visits', 'summaries'] as const;

export function parseWing(data: unknown): WingRecording {
  if (!isObject(data)) throw invalid('the file is not a JSON object');
  const meta = requireObject(data, 'meta', '');
  requireContractVersion(meta, 'Wing recording');
  for (const key of ['durationS', 'startClockS', 'frameRateHz']) requireNumber(meta, key, 'meta.');
  if (typeof meta.postureSource !== 'string') throw invalid('"meta.postureSource" is missing');

  const layout = requireObject(data, 'layout', '');
  for (const key of ['rooms', 'walls', 'openings', 'furniture', 'zones']) {
    requireArray(layout, key, 'layout.');
  }
  requireObject(data, 'robot', '');
  for (const key of SECTIONS) requireArray(data, key, '');

  const frames = requireTimed(requireArray(data, 'frames', ''), 'frames');
  if (frames.length === 0) throw invalid('it has no frames');
  if (!isSortedByTime(frames)) throw invalid('frames are not in time order');

  const events = requireArray(data, 'events', '');
  events.forEach((item, i) => {
    if (!isObject(item) || !isObject(item.event) || typeof item.event.t !== 'number') {
      throw invalid(`events[${i}].event.t is missing`);
    }
  });
  const breathing = requireTimed(requireArray(data, 'breathing', ''), 'breathing');

  const wing = data as unknown as WingRecording;
  return {
    ...wing,
    events: [...(events as WingEvent[])].sort((a, b) => a.event.t - b.event.t),
    breathing: byTime(breathing) as WingRecording['breathing'],
  };
}
