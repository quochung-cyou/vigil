/**
 * The radar's waves as the physics view draws them, from the ceiling
 * radar's configuration: wavelength, the configured range points, how much
 * the drift of the fronts is slowed, and the magnified inset's scale. Pure,
 * except INSET_PROBE, the per-frame hand-over from the 3D view to the inset.
 */
import { pointDistanceM, type CeilingRadar } from '@/data/radar/ceilingRadar';
import type { BeamParams } from './beamShader';

/** On screen the fronts drift outward this many wavelengths per second. */
export const FRONT_RATE_HZ = 0.5;

/** The inset shows this much of the beam along its axis, metres (about six wavelengths). */
export const INSET_WINDOW_M = 0.03;

export function beamParams(r: CeilingRadar): BeamParams {
  return {
    lambdaM: r.wavelengthM,
    frontRateHz: FRONT_RATE_HZ,
    rangeStartM: pointDistanceM(r, 0),
    rangeStepM: r.stepLength * r.pointSpacingM,
    rangeCount: r.numPoints,
  };
}

/** How much slower than the real carrier the fronts move (60.5 GHz / 0.5 Hz). */
export function slowdown(r: CeilingRadar): number {
  return r.carrierHz / FRONT_RATE_HZ;
}

/** 1.21e11 → "1.2 × 10¹¹". */
export function formatPowerOfTen(x: number, digits = 1): string {
  const exp = Math.floor(Math.log10(x));
  const mantissa = x / 10 ** exp;
  const sup = String(exp)
    .split('')
    .map((ch) => '⁰¹²³⁴⁵⁶⁷⁸⁹'[Number(ch)] ?? ch)
    .join('');
  return `${mantissa.toFixed(digits)} × 10${sup}`;
}

/** The inset's magnification over the 3D view at the chest (null until the view has measured). */
export function magnification(insetPxPerM: number, viewPxPerM: number): number | null {
  return viewPxPerM > 0 ? insetPxPerM / viewPxPerM : null;
}

/** Wavefront offsets (fraction of a wavelength, 0 … 1) at time t: they drift outward. */
export function frontPhase(tS: number): number {
  const p = (tS * FRONT_RATE_HZ) % 1;
  return p < 0 ? p + 1 : p;
}

/** Written by the 3D view every frame, read by the inset: the view's scale at the chest and the breath. */
export const INSET_PROBE = {
  /** Screen pixels per metre at the chest in the 3D view. */
  viewPxPerM: 0,
  /** The resident's chest excursion from the recording, metres (true size). */
  breathM: 0,
  /** Distance from the antenna to the chest along the beam, metres. */
  distanceM: 0,
};
