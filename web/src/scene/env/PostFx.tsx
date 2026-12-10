/**
 * The finishing pass: ambient occlusion, a restrained bloom that only
 * catches HDR glows (emissive > 1), AgX tone mapping, a soft vignette and a
 * whisper of film grain, each as the current render tier allows
 * (scene/env/quality.ts), then SMAA. The effect list changes with the tier;
 * the composer (and its multisampling) never does, so a tier change cannot
 * blank the view.
 *
 * @react-three/postprocessing re-adds its passes (and rebuilds render
 * targets) whenever it receives new effect elements, so this component is
 * memoized on its primitive props and builds the effect list only when the
 * tier or a setting changes: a page re-rendering above the canvas never
 * touches the composer.
 */
import {
  Bloom,
  EffectComposer,
  N8AO,
  Noise,
  SMAA,
  ToneMapping,
  Vignette,
} from '@react-three/postprocessing';
import { BlendFunction, ToneMappingMode } from 'postprocessing';
import { memo, useMemo, type ReactElement } from 'react';
import { useViewStore } from '@/data/store/viewStore';
import { QUALITY_SETTINGS, type QualitySettings } from './quality';

export interface PostFxProps {
  /** AO radius in metres (scene scale). */
  aoRadius?: number;
  bloom?: number;
  grain?: boolean;
}

/** The effect elements for a tier and settings (stable for equal inputs via useMemo). */
function buildEffects(
  tier: QualitySettings,
  aoRadius: number,
  bloom: number,
  grain: boolean,
): ReactElement[] {
  const effects: ReactElement[] = [];
  if (tier.ao) {
    effects.push(
      <N8AO
        key="ao"
        halfRes
        aoRadius={aoRadius}
        distanceFalloff={0.8}
        intensity={2.4}
        quality="medium"
        color="black"
      />,
    );
  }
  if (tier.bloom) {
    effects.push(
      <Bloom
        key="bloom"
        mipmapBlur
        luminanceThreshold={1}
        luminanceSmoothing={0.25}
        intensity={bloom}
        radius={0.72}
      />,
    );
  }
  effects.push(
    <ToneMapping key="tone" mode={ToneMappingMode.AGX} />,
    <Vignette key="vignette" offset={0.28} darkness={0.62} />,
  );
  if (grain && tier.grain) {
    effects.push(
      <Noise key="grain" premultiply blendFunction={BlendFunction.SOFT_LIGHT} opacity={0.18} />,
    );
  }
  effects.push(<SMAA key="smaa" />);
  return effects;
}

export const PostFx = memo(function PostFx({
  aoRadius = 0.5,
  bloom = 0.65,
  grain = true,
}: PostFxProps) {
  const quality = useViewStore((s) => s.quality);
  const effects = useMemo(
    () => buildEffects(QUALITY_SETTINGS[quality], aoRadius, bloom, grain),
    [quality, aoRadius, bloom, grain],
  );
  return (
    <EffectComposer multisampling={0} enableNormalPass={false}>
      {effects}
    </EffectComposer>
  );
});
