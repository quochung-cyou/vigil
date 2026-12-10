/**
 * The stage kit's one light rig for object and building stages (Hardware,
 * Physics, System, the organisation's homes, onboarding). The apartment
 * pages keep env/Lighting.tsx, which follows the clock (sun, moon, lamps);
 * both draw from the same palette (materials/palette.ts), so a robot looks
 * the same on the Hardware page as in the Twin.
 *
 *  - night: a dim warm key with soft shadows, a cool moon rim, a low fill;
 *  - day: the same directions, brighter, with a lighter fill.
 * The key and rim sit at fixed azimuths relative to the stage camera's
 * default azimuth, so every stage is lit from the same side. Lights are
 * never toggled (light count is part of every shader's cache key): a
 * change of mode only changes intensities.
 */
import { useEffect, useState } from 'react';
import { Object3D } from 'three';
import type { Vec3 } from '@/lib/vec';
import { toSceneVec } from '@/scene/coords';
import { PALETTE } from '@/scene/materials/palette';
import {
  STAGE_KEY_AZIMUTH,
  STAGE_LIGHT_LEVELS,
  STAGE_RIM_AZIMUTH,
  type StageLightMode,
} from './stageLook';

export interface StageLightsProps {
  /** World point the key light aims at (the subject's centre). */
  target: Vec3;
  /** Subject radius, metres: sets light distances and the shadow frustum. */
  radius: number;
  mode?: StageLightMode;
  shadows?: boolean;
}

function around(target: Vec3, azimuth: number, distance: number, height: number): Vec3 {
  return [
    target[0] + Math.cos(azimuth) * distance,
    target[1] + Math.sin(azimuth) * distance,
    target[2] + height,
  ];
}

export function StageLights({ target, radius, mode = 'night', shadows = true }: StageLightsProps) {
  const level = STAGE_LIGHT_LEVELS[mode];
  const r = Math.max(0.2, radius);
  const t = toSceneVec(target);
  const key = toSceneVec(around(target, STAGE_KEY_AZIMUTH, r * 2.2, r * 3));
  const rim = toSceneVec(around(target, STAGE_RIM_AZIMUTH, r * 2.6, r * 1.6));
  const extent = r * 1.6;
  // The key light aims at the subject: its target must be in the scene for the
  // direction and the shadow frustum to follow it.
  const [aim] = useState(() => new Object3D());
  const [tx, ty, tz] = t;
  useEffect(() => {
    aim.position.set(tx, ty, tz);
    aim.updateMatrixWorld();
  }, [aim, tx, ty, tz]);
  return (
    <>
      <primitive object={aim} />
      <ambientLight color={PALETTE.keyLight} intensity={level.ambient} />
      <hemisphereLight color={PALETTE.fill} groundColor={PALETTE.ground} intensity={level.hemi} />
      <directionalLight
        color={PALETTE.keyLight}
        intensity={level.key}
        position={key}
        target={aim}
        castShadow={shadows}
        shadow-mapSize={[1024, 1024]}
        shadow-bias={-0.0004}
        shadow-camera-left={-extent}
        shadow-camera-right={extent}
        shadow-camera-top={extent}
        shadow-camera-bottom={-extent}
        shadow-camera-near={0.05}
        shadow-camera-far={r * 10}
      />
      <directionalLight color={PALETTE.moonlight} intensity={level.rim} position={rim} />
    </>
  );
}
