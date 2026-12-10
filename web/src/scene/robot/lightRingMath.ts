/**
 * Light ring behaviour per LightMode as normalised levels in [0, 1]:
 * the ring itself, the amber pool it throws on the floor, and the small
 * point light that tints nearby furniture.
 *
 *   Off        dark
 *   AmberPath  steady amber path light (≥ 590 nm, minimal melanopic effect)
 *   Attention  a calm 1 Hz pulse
 *   Talking    speech-like flicker while two-way audio is open
 */
import type { LightMode } from '@/data/contract';
import { clamp01, damp, TAU } from '@/lib/math';

export interface RingLevels {
  ring: number;
  pool: number;
  point: number;
}

export const ATTENTION_HZ = 1;

export function ringLevels(mode: LightMode, tS: number): RingLevels {
  switch (mode) {
    case 'Off':
      return { ring: 0, pool: 0, point: 0 };
    case 'AmberPath':
      return { ring: 1, pool: 1, point: 1 };
    case 'Attention': {
      const pulse = 0.5 + 0.5 * Math.cos(TAU * ATTENTION_HZ * tS);
      return { ring: 0.35 + 0.65 * pulse, pool: 0.55 + 0.45 * pulse, point: 0.5 + 0.5 * pulse };
    }
    case 'Talking': {
      const syllables = Math.abs(Math.sin(TAU * 2.7 * tS) * Math.sin(TAU * 0.9 * tS + 0.6));
      const voice = clamp01(0.55 + 0.45 * syllables);
      return { ring: voice, pool: 0.7, point: 0.55 + 0.3 * voice };
    }
  }
}

/** Smooth level changes between frames so mode switches fade rather than snap. */
export function approachLevels(
  current: RingLevels,
  target: RingLevels,
  dtS: number,
  rate = 10,
): RingLevels {
  return {
    ring: damp(current.ring, target.ring, rate, dtS),
    pool: damp(current.pool, target.pool, rate, dtS),
    point: damp(current.point, target.point, rate, dtS),
  };
}
