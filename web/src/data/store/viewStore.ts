/** 3D view preferences: camera preset, overlay layers and render quality. */
import { create } from 'zustand';

/**
 * `camera`: the 3D view from the ceiling camera's own pose (scene/camera/useSensorView, flown to by the twin's single camera).
 * `sensor`: only what the ceiling camera measured (its point cloud, scene/sensors/clouds), from the same pose, then free orbit.
 */
export const CAMERA_PRESETS = ['overview', 'bedside', 'robot-follow', 'camera', 'sensor'] as const;
export type CameraPreset = (typeof CAMERA_PRESETS)[number];

/** `clouds`: the depth sensors' measured point clouds (scene/sensors/clouds). */
export const SCENE_LAYERS = [
  'detections',
  'sensors',
  'zones',
  'path',
  'labels',
  'alarms',
  'clouds',
] as const;
export type SceneLayer = (typeof SCENE_LAYERS)[number];

/** Render tiers, best first. What each one draws: scene/env/quality.ts. */
export const QUALITY_TIERS = ['high', 'medium', 'low'] as const;
export type RenderQuality = (typeof QUALITY_TIERS)[number];

/** Body display modes: the rigged mesh, or the same skinned body as a point cloud. */
export const BODY_STYLES = ['mesh', 'points'] as const;
export type BodyStyle = (typeof BODY_STYLES)[number];

export function isBodyStyle(value: string | null): value is BodyStyle {
  return value !== null && (BODY_STYLES as readonly string[]).includes(value);
}

export interface ViewState {
  preset: CameraPreset;
  /** Bumped when the same preset is chosen again, so the camera re-frames. */
  presetNonce: number;
  layers: Record<SceneLayer, boolean>;
  quality: RenderQuality;
  /** Set from the URL (`?quality=`): the adaptive step-down leaves it alone. */
  qualityPinned: boolean;
  /**
   * Still mode (`?still=1`, used for captures): canvases stop their render
   * loop once the scene is ready and only redraw on demand.
   */
  still: boolean;
  /** How people are drawn in every 3D view (scene/people/points): rigged mesh or point cloud. */
  bodyStyle: BodyStyle;
  /** The skeleton overlay on every person (scene/people/points). */
  skeleton: boolean;
  setBodyStyle: (style: BodyStyle) => void;
  setSkeleton: (on: boolean) => void;
  setPreset: (preset: CameraPreset) => void;
  toggleLayer: (layer: SceneLayer) => void;
  setLayer: (layer: SceneLayer, on: boolean) => void;
  /** Pin a tier (URL, settings). */
  setQuality: (quality: RenderQuality) => void;
  /** Adaptive: one tier down when frames are slow, unless pinned. Returns whether it changed. */
  stepDownQuality: () => boolean;
  setStill: (still: boolean) => void;
}

export const useViewStore = create<ViewState>()((set, get) => ({
  preset: 'overview',
  presetNonce: 0,
  // Lean by default (the resident view, docs/SITE_MAP.md): the apartment, its
  // people and the alarms; every other layer is one toggle away.
  layers: {
    detections: false,
    sensors: false,
    zones: false,
    path: false,
    labels: false,
    alarms: true,
    clouds: false,
  },
  quality: 'high',
  qualityPinned: false,
  still: false,
  bodyStyle: 'mesh',
  skeleton: false,
  setBodyStyle: (bodyStyle) => set({ bodyStyle }),
  setSkeleton: (skeleton) => set({ skeleton }),
  setPreset: (preset) => set((s) => ({ preset, presetNonce: s.presetNonce + 1 })),
  toggleLayer: (layer) => set((s) => ({ layers: { ...s.layers, [layer]: !s.layers[layer] } })),
  setLayer: (layer, on) => set((s) => ({ layers: { ...s.layers, [layer]: on } })),
  setQuality: (quality) => set({ quality, qualityPinned: true }),
  stepDownQuality: () => {
    const s = get();
    const next = lowerQuality(s.quality);
    if (s.qualityPinned || !next) return false;
    set({ quality: next });
    return true;
  },
  setStill: (still) => set({ still }),
}));

/** The next tier down, or null at the bottom. */
export function lowerQuality(q: RenderQuality): RenderQuality | null {
  return QUALITY_TIERS[QUALITY_TIERS.indexOf(q) + 1] ?? null;
}

export function isRenderQuality(value: string | null): value is RenderQuality {
  return value !== null && (QUALITY_TIERS as readonly string[]).includes(value);
}

export function isCameraPreset(value: string | null): value is CameraPreset {
  return value !== null && (CAMERA_PRESETS as readonly string[]).includes(value);
}
