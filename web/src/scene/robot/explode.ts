/**
 * Exploded view: how far each part moves away from its assembled place for
 * an explode factor k in [0, 1]. Distances scale with the robot so the
 * view works for any spec; parts keep their vertical order.
 */
import { smoothstep } from '@/lib/math';
import type { RobotDimensions } from './robotDimensions';

export interface ExplodeOffsets {
  /** Upward lift of the light ring, metres. */
  ring: number;
  /** Upward lift of the domed top shell. */
  dome: number;
  /** Upward lift of each neck tube (outermost first). */
  neck: [number, number, number];
  /** Upward lift of the head. */
  head: number;
  /** Sideways travel of each drive wheel, away from the body. */
  wheels: number;
  /** Drop of the bumper band. */
  bumper: number;
}

/** Ease so parts start and finish gently. */
export function easeExplode(k: number): number {
  return smoothstep(0, 1, k);
}

export function explodeOffsets(dims: RobotDimensions, k: number): ExplodeOffsets {
  const e = easeExplode(k);
  const unit = dims.baseHeight;
  const ring = 0.5 * unit * e;
  const dome = 0.95 * unit * e;
  const neck: [number, number, number] = [1.25 * unit * e, 1.5 * unit * e, 1.75 * unit * e];
  return {
    ring,
    dome,
    neck,
    head: 2.2 * unit * e,
    wheels: dims.baseRadius * 0.95 * e,
    bumper: -0.12 * unit * e,
  };
}
