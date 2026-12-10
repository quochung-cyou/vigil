import type { WorldFrame } from '@/data/contract';
import { bracket } from './frameIndex';
import { interpolateFrame } from './interpolate';

/**
 * The world at time `t`, interpolated from an ascending frame sequence.
 * Clamps outside the recorded range; null when there are no frames.
 */
export function sampleFrames(frames: readonly WorldFrame[], t: number): WorldFrame | null {
  const b = bracket(frames, t);
  if (!b) return null;
  const a = frames[b.i0];
  const c = frames[b.i1];
  if (!a || !c) return null;
  return interpolateFrame(a, c, b.alpha);
}
