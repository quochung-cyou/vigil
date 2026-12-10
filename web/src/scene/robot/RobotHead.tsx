/**
 * The head: a warm-white shell with a dark fabric visor, two soft LED eyes
 * and the camera behind a visible mechanical shutter that slides aside when
 * the robot responds. Height follows the neck; pitch follows headPitchRad.
 */
import { useFrame } from '@react-three/fiber';
import { useEffect, useMemo, useRef, type ReactNode } from 'react';
import { SphereGeometry, type Group } from 'three';
import { damp } from '@/lib/math';
import { UNIT_CYLINDER, UNIT_SPHERE } from '@/scene/materials/geometries';
import { useMaterials } from '@/scene/materials/materialsContext';
import { RoundedBox } from '@react-three/drei';
import { formatNumber } from '@/lib/format';
import {
  EYE_ELEVATION,
  eyeAzimuth,
  headSurfacePoint,
  LENS_ELEVATION,
  SHUTTER_TRAVEL,
} from './headGeometry';
import { PartLabel } from './PartLabel';
import type { RobotPartProps } from './robotFrame';
import { headCenterZ } from './robotDimensions';

function useVisorGeometry(): SphereGeometry {
  const geometry = useMemo(() => {
    const width = 1.95;
    const height = 1.25;
    return new SphereGeometry(
      1.012,
      40,
      20,
      Math.PI - width / 2,
      width,
      Math.PI / 2 - height / 2,
      height,
    );
  }, []);
  useEffect(() => () => geometry.dispose(), [geometry]);
  return geometry;
}

export function RobotHead({
  dims,
  frame,
  labels,
  children,
}: RobotPartProps & { children?: ReactNode }) {
  const m = useMaterials();
  const head = useRef<Group>(null);
  const shutter = useRef<Group>(null);
  const visor = useVisorGeometry();
  const { radius: r, height: h, eyeRadius, shutterRadius } = dims.head;
  const az = eyeAzimuth(dims);
  const lens = headSurfacePoint(dims, 0, LENS_ELEVATION);

  useFrame((_, dt) => {
    const { pose, offsets } = frame.current;
    if (head.current) {
      head.current.position.y = headCenterZ(dims, pose?.neckM ?? dims.neckMin) + offsets.head;
      head.current.rotation.z = pose?.headPitchRad ?? 0;
    }
    if (shutter.current) {
      const target = pose?.shutterOpen ? shutterRadius * SHUTTER_TRAVEL : 0;
      shutter.current.position.z = damp(shutter.current.position.z, target, 8, Math.min(dt, 0.1));
    }
  });

  return (
    <group ref={head}>
      <mesh geometry={UNIT_SPHERE} material={m.robotShell} scale={[r, h / 2, r]} castShadow />
      <mesh geometry={visor} material={m.robotFace} scale={[r, h / 2, r]} />
      {[az, -az].map((a) => (
        <mesh
          key={a}
          geometry={UNIT_SPHERE}
          material={m.robotEye}
          position={headSurfacePoint(dims, a, EYE_ELEVATION, 1.005)}
          scale={eyeRadius}
        />
      ))}
      <group position={lens} rotation={[0, 0, LENS_ELEVATION]}>
        <mesh
          geometry={UNIT_CYLINDER}
          material={m.robotLens}
          rotation={[0, 0, -Math.PI / 2]}
          scale={[shutterRadius * 0.72, shutterRadius * 0.5, shutterRadius * 0.72]}
        />
        <group ref={shutter}>
          <RoundedBox
            args={[shutterRadius * 0.3, shutterRadius * 2.1, shutterRadius * 2.1]}
            radius={shutterRadius * 0.12}
            position={[shutterRadius * 0.45, 0, 0]}
            material={m.robotBumper}
          />
        </group>
      </group>
      <PartLabel
        at={[0, h / 2 + 0.01, 0]}
        title="Head"
        detail={`Ø ${formatNumber(r * 2000, 0)} mm · shutter · LED eyes`}
        visible={labels}
      />
      {children}
    </group>
  );
}
