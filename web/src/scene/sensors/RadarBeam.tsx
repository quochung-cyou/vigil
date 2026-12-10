/**
 * A radar's main lobe as a translucent cone along its axis: half-angle from
 * the mean of its [horizontal, vertical] beam width, length = range (cut at
 * the floor). Positioned by a world mount, or relative (robot head) when
 * `relative` is set.
 */
import { useFrame } from '@react-three/fiber';
import { useEffect, useMemo } from 'react';
import { ConeGeometry, Quaternion, Vector3 } from 'three';
import type { SensorSpec } from '@/data/contract';
import type { Vec3 } from '@/lib/vec';
import { toSceneDir, toSceneVec } from '@/scene/coords';
import { PALETTE } from '@/scene/materials/palette';
import { createBeamMaterial } from './beamMaterial';
import { rayEnd } from './frustumGeometry';

export interface RadarBeamProps {
  sensor: SensorSpec;
  /** Draw at the local origin (inside a moving parent) instead of the world mount. */
  relative?: boolean;
  color?: string;
}

export function RadarBeam({ sensor, relative = false, color = PALETTE.radar }: RadarBeamProps) {
  const origin: Vec3 = relative ? [0, 0, 0] : sensor.mount;
  const length = relative
    ? sensor.rangeM
    : Math.hypot(...sub(rayEnd(sensor.mount, sensor.axis, sensor.rangeM).point, sensor.mount));
  const halfAngle = (((sensor.fovDeg[0] + sensor.fovDeg[1]) / 4) * Math.PI) / 180;
  const geometry = useMemo(() => {
    const g = new ConeGeometry(Math.tan(halfAngle) * length, length, 48, 1, true);
    // Apex at the origin, opening along −y; flip so the cone grows along +y from the apex.
    g.translate(0, -length / 2, 0);
    g.scale(1 / length, 1 / length, 1 / length);
    g.rotateX(Math.PI);
    return g;
  }, [halfAngle, length]);
  const material = useMemo(() => createBeamMaterial(color), [color]);
  const quaternion = useMemo(() => {
    const dir = new Vector3(...toSceneDir(sensor.axis)).normalize();
    return new Quaternion().setFromUnitVectors(new Vector3(0, 1, 0), dir);
  }, [sensor.axis]);

  useEffect(
    () => () => {
      geometry.dispose();
      material.dispose();
    },
    [geometry, material],
  );
  useFrame(({ clock }) => {
    const u = material.uniforms.uTime;
    if (u) u.value = clock.elapsedTime;
  });

  return (
    <mesh
      geometry={geometry}
      material={material}
      position={toSceneVec(origin)}
      quaternion={quaternion}
      scale={length}
      renderOrder={2}
    />
  );
}

function sub(a: Vec3, b: Vec3): Vec3 {
  return [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
}
