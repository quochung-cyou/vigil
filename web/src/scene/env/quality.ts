/**
 * What each render tier draws. The scene starts at "high" and steps down one
 * tier when frames are slow (SceneCanvas), unless `?quality=` pins a tier.
 *
 * A tier change must never blank the view, so tiers differ only in what can
 * change on a live canvas without rebuilding anything: the pixel ratio and
 * which effects run. The composer itself is never recreated (no MSAA
 * setting to change; SMAA anti-aliases every tier, its lookup textures load
 * once at start), and lights and shadow casters are the same in every tier
 * (three.js builds every material's shader for them).
 */
import type { RenderQuality } from '@/data/store/viewStore';

export interface QualitySettings {
  /** Upper bound of the device-pixel ratio (HiDPI screens draw more pixels). */
  maxDpr: number;
  /** Screen-space ambient occlusion (N8AO, half resolution). */
  ao: boolean;
  /** HDR bloom on emissive glows (mipmap blur). */
  bloom: boolean;
  /** Film grain. */
  grain: boolean;
}

export const QUALITY_SETTINGS: Record<RenderQuality, QualitySettings> = {
  high: { maxDpr: 1.5, ao: true, bloom: true, grain: true },
  medium: { maxDpr: 1.25, ao: false, bloom: true, grain: false },
  low: { maxDpr: 1, ao: false, bloom: false, grain: false },
};
