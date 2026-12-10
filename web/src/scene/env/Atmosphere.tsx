import { useThree } from '@react-three/fiber';
import { useEffect } from 'react';
import { Color, Fog } from 'three';
import { PALETTE } from '@/scene/materials/palette';
import { backdropTexture } from '@/scene/materials/textures';

export interface AtmosphereProps {
  /** Fog distances from the camera, metres; omit for no fog. */
  fog?: readonly [number, number];
  /** Backdrop colours. The stage kit uses one backdrop on every page (PALETTE.background);
   *  page-specific overrides are being removed (docs/visual/2026-11-12, item 20). */
  inner?: string;
  outer?: string;
}

/** Warm-black vignette backdrop and an optional depth fog toward the outer colour. */
export function Atmosphere({
  fog,
  inner = PALETTE.background.inner,
  outer = PALETTE.background.outer,
}: AtmosphereProps) {
  const scene = useThree((s) => s.scene);
  const near = fog?.[0];
  const far = fog?.[1];
  useEffect(() => {
    const previous = { background: scene.background, fog: scene.fog };
    scene.background = backdropTexture(inner, outer);
    scene.fog =
      near !== undefined && far !== undefined ? new Fog(new Color(outer), near, far) : null;
    return () => {
      scene.background = previous.background;
      scene.fog = previous.fog;
    };
  }, [scene, inner, outer, near, far]);
  return null;
}
