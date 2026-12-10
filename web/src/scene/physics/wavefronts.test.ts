import { describe, expect, it } from 'vitest';
import { parseCeilingRadar } from '@/data/radar/ceilingRadar';
import radarText from '../../../public/radar/ceiling_radar.json?raw';
import {
  beamParams,
  formatPowerOfTen,
  frontPhase,
  FRONT_RATE_HZ,
  INSET_WINDOW_M,
  magnification,
  slowdown,
} from './wavefronts';

const radar = parseCeilingRadar(JSON.parse(radarText));

describe('wavefronts from the radar configuration', () => {
  it('space the fronts one carrier wavelength apart', () => {
    const p = beamParams(radar);
    expect(p.lambdaM).toBe(radar.speedOfLightMS / radar.carrierHz);
    expect(p.lambdaM * 1000).toBeCloseTo(4.96, 2);
  });

  it('put the range rings at the configured range points', () => {
    const p = beamParams(radar);
    expect(p.rangeStartM).toBeCloseTo(radar.rangeM[0]);
    expect(p.rangeStepM).toBeCloseTo(0.06);
    expect(p.rangeCount).toBe(radar.numPoints);
  });

  it('state how much the drift is slowed', () => {
    expect(slowdown(radar)).toBeCloseTo(60.5e9 / FRONT_RATE_HZ);
    expect(formatPowerOfTen(1.21e11)).toBe('1.2 × 10¹¹');
    expect(formatPowerOfTen(6.05e10)).toBe('6.0 × 10¹⁰');
  });

  it('give the inset a magnification over the view and about six wavelengths of beam', () => {
    expect(magnification(6000, 200)).toBe(30);
    expect(magnification(6000, 0)).toBeNull();
    expect(INSET_WINDOW_M / radar.wavelengthM).toBeGreaterThan(5);
    expect(INSET_WINDOW_M / radar.wavelengthM).toBeLessThan(7);
  });

  it('drift outward and wrap every wavelength', () => {
    expect(frontPhase(0)).toBe(0);
    expect(frontPhase(1)).toBeCloseTo(FRONT_RATE_HZ % 1);
    expect(frontPhase(1 / FRONT_RATE_HZ)).toBeCloseTo(0);
    expect(frontPhase(-0.5)).toBeGreaterThanOrEqual(0);
  });
});
