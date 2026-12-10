/**
 * How long the room node's perception took on each frame of a recording
 * (`recordings/<id>_perception_timing.json`, written by vigil_wing_record
 * beside `<id>_perception.json`): the host's wall-clock measurement, kept
 * out of the perception file so that file is the same bytes on every run.
 * Checked strictly on load; tied to its perception file frame for frame.
 */
import type { FrameTiming, PerceptionRecording, PerceptionTiming } from '@/data/contract';
import { checks, type Checks } from './checks';

const c: Checks = checks('perception timing');

export function parsePerceptionTiming(data: unknown): PerceptionTiming {
  const root = c.object(data, 'the file');
  const recording = c.str(root, 'recording', '');
  const frames = c.list(root, 'frames', '');
  if (frames.length === 0) c.fail('frames is empty');
  let last = -Infinity;
  const out: FrameTiming[] = frames.map((f, i) => {
    const path = `frames[${i}].`;
    const o = c.object(f, `frames[${i}]`);
    const t = c.num(o, 't', path);
    if (t < last) c.fail(`${path}t goes back in time`);
    last = t;
    return { t, latencyMs: c.num(o, 'latencyMs', path) };
  });
  return { recording, frames: out };
}

/**
 * The latency of every frame of `night`, ms, from its timing file. An error
 * unless the file is that recording's, one entry per frame at the frame's time.
 */
export function frameLatencies(night: PerceptionRecording, timing: PerceptionTiming): number[] {
  if (timing.recording !== night.recording)
    throw new Error(`the perception timing is for "${timing.recording}", not "${night.recording}"`);
  if (timing.frames.length !== night.frames.length)
    throw new Error(
      `the perception timing has ${timing.frames.length} frames, the perception ${night.frames.length}`,
    );
  return night.frames.map((f, i) => {
    const x = timing.frames[i] as FrameTiming;
    if (x.t !== f.t)
      throw new Error(`the perception timing's frame ${i} is at ${x.t} s, not ${f.t} s`);
    return x.latencyMs;
  });
}
