/**
 * The stage kit's one look for object and building stages: light levels per
 * mode and the light directions relative to the stage camera. Colours come
 * from materials/palette.ts; the backdrop is the canvas default
 * (PALETTE.background) on every page.
 */
import { STAGE_AZIMUTH } from '@/scene/camera/stageFraming';

export type StageLightMode = 'night' | 'day';

/** Intensities per mode [D]: the Physics/Hardware night studio and its daylight counterpart. */
export const STAGE_LIGHT_LEVELS: Record<
  StageLightMode,
  { ambient: number; hemi: number; key: number; rim: number }
> = {
  night: { ambient: 0.18, hemi: 0.45, key: 1.1, rim: 0.55 },
  day: { ambient: 0.35, hemi: 0.9, key: 2.2, rim: 0.3 },
};

/** Key light 40° counter-clockwise from the camera's side, rim behind and to the right [D]. */
export const STAGE_KEY_AZIMUTH = STAGE_AZIMUTH + (40 * Math.PI) / 180;
export const STAGE_RIM_AZIMUTH = STAGE_AZIMUTH + Math.PI - (30 * Math.PI) / 180;
