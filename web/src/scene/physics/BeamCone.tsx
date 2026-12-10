import { useFrame } from '@react-three/fiber';
import { useEffect, useMemo } from 'react';
import { ConeGeometry, Quaternion, Vector3 } from 'three';
import type { Vec3 } from '@/lib/vec';
import { toSceneDir, toSceneVec } from '@/scene/coords';
import { createBeamMaterial, type BeamParams } from './beamShader';
import { beamRadius } from './radarGeometry';

export interface BeamConeProps {
  /** Antenna position, world metres. */
  mount: Vec3;
  /** Beam axis, world direction. */
  axis: Vec3;
  /** Full half-power beam width, degrees. */
  fovDeg: number;
  /** Length to draw, metres (to the target or the range). */
  length: number;
  color: string;
  /** Wavelength, front drift and range points from the radar configuration. */
  params: BeamParams;
}

const DOWN = new Vector3(0, -1, 0);

/** The radar beam as a translucent cone from the antenna along its axis, to scale. */
export function BeamCone({ mount, axis, fovDeg, length, color, params }: BeamConeProps) {
  const geometry = useMemo(() => {
    // Apex at the origin, base one unit down the -y axis; scaled per beam below.
    const g = new ConeGeometry(1, 1, 96, 1, true);
    g.translate(0, -0.5, 0);
    return g;
  }, []);
  const material = useMemo(() => createBeamMaterial(color, params), [color, params]);
  useEffect(
    () => () => {
      geometry.dispose();
      material.dispose();
    },
    [geometry, material],
  );
  const quaternion = useMemo(() => {
    const dir = new Vector3(...toSceneDir(axis)).normalize();
    return new Quaternion().setFromUnitVectors(DOWN, dir);
  }, [axis]);
  const radius = beamRadius(length, fovDeg);

  useFrame(({ clock }) => {
    const u = material.uniforms;
    if (u.uTime) u.uTime.value = clock.elapsedTime;
    if (u.uLength) u.uLength.value = length;
    if (u.uRadius) u.uRadius.value = radius;
  });

  return (
    <mesh
      geometry={geometry}
      material={material}
      position={toSceneVec(mount)}
      quaternion={quaternion}
      scale={[radius, length, radius]}
      renderOrder={2}
    />
  );
}
