/**
 * Interior lighting for the apartment model: moonlight through the windows
 * (cool, shadowed), a warm gallery key light, a cool hemisphere fill, and the
 * ceiling lights of each room driven by `WorldFrame.roomLight`. `daylight`
 * (0 night → 1 day) shifts the moon into a warm sun.
 */
import { useFrame } from '@react-three/fiber';
import { useMemo, useRef } from 'react';
import {
  Color,
  Object3D,
  type DirectionalLight,
  type HemisphereLight,
  type PointLight,
} from 'three';
import type { Layout } from '@/data/contract';
import { centroid } from '@/lib/geometry2d';
import { lerp } from '@/lib/math';
import { toScene, toSceneVec } from '@/scene/coords';
import { useSceneFrame } from '@/scene/frame/sceneFrameContext';
import { PALETTE } from '@/scene/materials/palette';
import { lightRig } from './lightRig';
import { useRoomLightsNeeded } from './roomLights';
import { ShadowScheduler } from './ShadowScheduler';

export interface LightingProps {
  layout: Layout;
  cameraAzimuth: number;
  /** 0 = night, 1 = full day. Read every frame. */
  daylight?: () => number;
}

const SUN = new Color('#fff1dc');
const MOON = new Color(PALETTE.moonlight);

export function Lighting({ layout, cameraAzimuth, daylight }: LightingProps) {
  const rig = useMemo(() => lightRig(layout, cameraAzimuth), [layout, cameraAzimuth]);
  const target = useMemo(() => new Object3D(), []);
  const moon = useRef<DirectionalLight>(null);
  const hemi = useRef<HemisphereLight>(null);
  const rooms = useRef<(PointLight | null)[]>([]);
  const frame = useSceneFrame();
  // Decided once per feed: lights that never turn on still cost every pixel (roomLights.ts).
  const roomLightsNeeded = useRoomLightsNeeded();
  const bound = rig.radius + 1.5;

  useFrame(() => {
    const day = daylight?.() ?? 0;
    const roomLight = frame.current?.roomLight ?? 0;
    if (moon.current) {
      moon.current.color.copy(MOON).lerp(SUN, day);
      moon.current.intensity = lerp(3.2, 3.6, day);
    }
    if (hemi.current) hemi.current.intensity = lerp(0.38, 1.2, day);
    for (const light of rooms.current) if (light) light.intensity = roomLight * 5;
  });

  return (
    <>
      <ShadowScheduler />
      <primitive object={target} position={toSceneVec(rig.center)} />
      <hemisphereLight ref={hemi} args={[PALETTE.fill, PALETTE.ground, 0.5]} />
      <ambientLight intensity={0.06} />
      <directionalLight
        ref={moon}
        position={toSceneVec(rig.moon)}
        target={target}
        color={PALETTE.moonlight}
        intensity={1.5}
        castShadow
        shadow-mapSize={[2048, 2048]}
        shadow-bias={-0.0004}
        shadow-normalBias={0.025}
        shadow-camera-left={-bound}
        shadow-camera-right={bound}
        shadow-camera-top={bound}
        shadow-camera-bottom={-bound}
        shadow-camera-near={1}
        shadow-camera-far={60}
      />
      <directionalLight
        position={toSceneVec(rig.key)}
        target={target}
        color={PALETTE.keyLight}
        intensity={0.4}
        castShadow={false}
        shadow-mapSize={[1024, 1024]}
        shadow-bias={-0.0005}
        shadow-normalBias={0.03}
        shadow-radius={6}
        shadow-camera-left={-bound}
        shadow-camera-right={bound}
        shadow-camera-top={bound}
        shadow-camera-bottom={-bound}
        shadow-camera-near={1}
        shadow-camera-far={80}
      />
      {(roomLightsNeeded ? layout.rooms : []).map((room, i) => (
        <pointLight
          key={room.id}
          ref={(el) => {
            rooms.current[i] = el;
          }}
          position={toScene(centroid(room.polygon), layout.ceilingHeightM - 0.2)}
          color={PALETTE.lampGlow}
          intensity={0}
          distance={7}
          decay={2}
        />
      ))}
    </>
  );
}
