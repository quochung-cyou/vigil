/**
 * The ceiling radar as the product configures it (vigil-core RadarConfig,
 * carrier and lens, published by tools/web_evidence/sync.py into
 * public/radar/ceiling_radar.json), and what follows from it: the
 * wavelength the wavefronts are drawn at and the measured range points.
 */
import { useEffect } from 'react';
import { create } from 'zustand';
import { assetUrl } from '@/data/config';
import { invalid, isObject, requireArray, requireNumber, requireObject } from '@/data/feeds/jsonChecks';
import { loadJsonRecording, type FetchLike } from '@/data/feeds/loadRecording';

export interface CeilingRadar {
  device: string;
  carrierHz: number;
  speedOfLightMS: number;
  wavelengthM: number;
  pointSpacingM: number;
  /** Configured measurement range [start, end], metres. */
  rangeM: [number, number];
  profile: string;
  startPoint: number;
  numPoints: number;
  stepLength: number;
  sweepsPerFrame: number;
  sweepRateHz: number;
  frameRateHz: number;
  radialResolutionFwhmM: number;
  lensDiameterM: number;
  /** Half-power beam width of the lens, degrees. */
  hpbwDeg: number;
}

export const CEILING_RADAR_FILE = 'radar/ceiling_radar.json';

export function parseCeilingRadar(data: unknown): CeilingRadar {
  if (!isObject(data)) throw invalid('ceiling_radar.json is not an object');
  const cfg = requireObject(data, 'config', '');
  const lens = requireObject(data, 'lens', '');
  const range = requireArray(data, 'rangeM', '');
  const [start, end] = range;
  if (range.length !== 2 || typeof start !== 'number' || typeof end !== 'number' || !(end > start)) {
    throw invalid('"rangeM" must be [start, end] with end > start');
  }
  if (typeof data.device !== 'string' || typeof cfg.profile !== 'string') {
    throw invalid('"device" and "config.profile" must be text');
  }
  const radar: CeilingRadar = {
    device: data.device,
    carrierHz: requireNumber(data, 'carrierHz', ''),
    speedOfLightMS: requireNumber(data, 'speedOfLightMS', ''),
    wavelengthM: requireNumber(data, 'wavelengthM', ''),
    pointSpacingM: requireNumber(data, 'pointSpacingM', ''),
    rangeM: [start, end],
    profile: cfg.profile,
    startPoint: requireNumber(cfg, 'startPoint', 'config.'),
    numPoints: requireNumber(cfg, 'numPoints', 'config.'),
    stepLength: requireNumber(cfg, 'stepLength', 'config.'),
    sweepsPerFrame: requireNumber(cfg, 'sweepsPerFrame', 'config.'),
    sweepRateHz: requireNumber(cfg, 'sweepRateHz', 'config.'),
    frameRateHz: requireNumber(cfg, 'frameRateHz', 'config.'),
    radialResolutionFwhmM: requireNumber(data, 'radialResolutionFwhmM', ''),
    lensDiameterM: requireNumber(lens, 'diameterM', 'lens.'),
    hpbwDeg: requireNumber(lens, 'hpbwDeg', 'lens.'),
  };
  // The wavelength is c / f; a file where it is not is inconsistent.
  if (Math.abs(radar.wavelengthM - radar.speedOfLightMS / radar.carrierHz) > 1e-9) {
    throw invalid('"wavelengthM" is not speedOfLightMS / carrierHz');
  }
  return radar;
}

/** Distance of range point k, metres (RadarConfig::point_distance_m). */
export function pointDistanceM(r: CeilingRadar, k: number): number {
  return (r.startPoint + k * r.stepLength) * r.pointSpacingM;
}

/** Every measured range point, metres. */
export function rangePoints(r: CeilingRadar): number[] {
  return Array.from({ length: r.numPoints }, (_, k) => pointDistanceM(r, k));
}

/** The carrier period, seconds. */
export function carrierPeriodS(r: CeilingRadar): number {
  return 1 / r.carrierHz;
}

interface RadarState {
  status: 'idle' | 'loading' | 'ready' | 'error';
  error: Error | null;
  radar: CeilingRadar | null;
  load: (fetchImpl?: FetchLike) => void;
}

export const useCeilingRadarStore = create<RadarState>()((set, get) => ({
  status: 'idle',
  error: null,
  radar: null,
  load: (fetchImpl) => {
    const s = get().status;
    if (s === 'loading' || s === 'ready') return;
    set({ status: 'loading', error: null });
    loadJsonRecording(assetUrl(CEILING_RADAR_FILE), parseCeilingRadar, fetchImpl).then(
      (radar) => set({ status: 'ready', radar }),
      (error: unknown) =>
        set({ status: 'error', error: error instanceof Error ? error : new Error(String(error)) }),
    );
  },
}));

export function useCeilingRadar(): Pick<RadarState, 'status' | 'error' | 'radar'> {
  const status = useCeilingRadarStore((s) => s.status);
  const error = useCeilingRadarStore((s) => s.error);
  const radar = useCeilingRadarStore((s) => s.radar);
  useEffect(() => useCeilingRadarStore.getState().load(), []);
  return { status, error, radar };
}
