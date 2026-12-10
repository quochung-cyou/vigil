/**
 * Deep links into a moment: `?t=137&speed=4&paused=1&view=bedside&hide=zones,sensors`
 * (and `quality=low` to pin a render tier).
 * Pure parsing here; the hook applies it once the feed knows its time range.
 */
import { PLAYBACK_SPEEDS, type PlaybackSpeed } from '@/data/timeline/clock';
import {
  isCameraPreset,
  isRenderQuality,
  SCENE_LAYERS,
  type CameraPreset,
  type RenderQuality,
  type SceneLayer,
} from '@/data/store/viewStore';

export interface UrlPlayback {
  t: number | null;
  speed: PlaybackSpeed | null;
  paused: boolean;
  view: CameraPreset | null;
  hide: SceneLayer[];
  /** Capture mode: stop render loops once scenes are ready. */
  still: boolean;
  /** Pinned render tier (`?quality=high|medium|low`), or null to adapt. */
  quality: RenderQuality | null;
}

export function parseUrlPlayback(params: URLSearchParams): UrlPlayback {
  const t = Number(params.get('t'));
  const speed = Number(params.get('speed'));
  const hide = (params.get('hide') ?? '')
    .split(',')
    .filter((l): l is SceneLayer => (SCENE_LAYERS as readonly string[]).includes(l));
  const view = params.get('view');
  const quality = params.get('quality');
  return {
    t: params.has('t') && Number.isFinite(t) ? t : null,
    speed: (PLAYBACK_SPEEDS as readonly number[]).includes(speed) ? (speed as PlaybackSpeed) : null,
    paused: params.get('paused') === '1',
    view: isCameraPreset(view) ? view : null,
    hide,
    still: params.get('still') === '1',
    quality: isRenderQuality(quality) ? quality : null,
  };
}
