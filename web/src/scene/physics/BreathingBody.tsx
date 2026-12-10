import { useFrame } from '@react-three/fiber';
import { useEffect, useMemo } from 'react';
import { BufferAttribute, BufferGeometry } from 'three';
import { damp } from '@/lib/math';
import { toScene, writeSceneVec, yawToScene } from '@/scene/coords';
import { useSceneFrame } from '@/scene/frame/sceneFrameContext';
import { PALETTE } from '@/scene/materials/palette';
import { createCloudMaterial } from './cloudShader';
import { BREATH_EXAGGERATION } from './physicsConstants';
import type { BedPose } from './radarGeometry';
import { torsoCloud } from './torsoCloud';

const POINTS = 5200;

export interface BreathingBodyProps {
  residentId: string;
  /** Where the resident lies in bed (from the recording). */
  pose: BedPose;
}

/**
 * The resident lying in bed as a blue point cloud whose chest rises and falls
 * with the simulator's chest excursion (breathM × BREATH_EXAGGERATION).
 * It fades out whenever the resident is not lying in bed.
 */
export function BreathingBody({ residentId, pose }: BreathingBodyProps) {
  const frame = useSceneFrame();
  const geometry = useMemo(() => {
    const cloud = torsoCloud(POINTS, 5);
    const scene = new Float32Array(cloud.count * 3);
    const src = cloud.positions;
    for (let i = 0; i < cloud.count; i++) {
      writeSceneVec(scene, i * 3, src[i * 3] ?? 0, src[i * 3 + 1] ?? 0, src[i * 3 + 2] ?? 0);
    }
    const g = new BufferGeometry();
    g.setAttribute('position', new BufferAttribute(scene, 3));
    g.setAttribute('aWeight', new BufferAttribute(cloud.weights, 1));
    return g;
  }, []);
  const material = useMemo(() => createCloudMaterial(PALETTE.resident, '#9fd0ff'), []);
  useEffect(
    () => () => {
      geometry.dispose();
      material.dispose();
    },
    [geometry, material],
  );

  useFrame(({ clock, gl }, dt) => {
    const person = frame.current?.people.find((p) => p.id === residentId);
    const inBed = person?.truthState === 'LyingInBed';
    const u = material.uniforms;
    if (u.uBreath) u.uBreath.value = inBed ? (person.breathM ?? 0) * BREATH_EXAGGERATION : 0;
    if (u.uOpacity) u.uOpacity.value = damp(u.uOpacity.value as number, inBed ? 0.9 : 0, 4, dt);
    if (u.uTime) u.uTime.value = clock.elapsedTime;
    if (u.uPixelRatio) u.uPixelRatio.value = gl.getPixelRatio();
  });

  return (
    <points
      geometry={geometry}
      material={material}
      position={toScene(pose.position, pose.supportHeightM)}
      rotation={[0, yawToScene(pose.yawRad), 0]}
      renderOrder={3}
    />
  );
}
