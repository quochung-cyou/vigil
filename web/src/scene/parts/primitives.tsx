/**
 * Building blocks for procedural models, positioned in WORLD-style local
 * coordinates (x, y on the floor, z up, metres) and converted through
 * `@/scene/coords`. They share unit geometries and library materials.
 */
import { RoundedBox } from '@react-three/drei';
import type { Material } from 'three';
import type { Vec2, Vec3 } from '@/lib/vec';
import { toScene, toSceneSize, toSceneVec } from '@/scene/coords';
import { UNIT_BOX, UNIT_CYLINDER, UNIT_SPHERE } from '@/scene/materials/geometries';
import { barTransform } from './barTransform';

interface Common {
  material: Material;
  cast?: boolean;
  receive?: boolean;
}

/** Box centred at `at` with size [x, y, z]. */
export function Block({
  at,
  size,
  material,
  cast = true,
  receive = true,
}: Common & { at: Vec3; size: Vec3 }) {
  return (
    <mesh
      geometry={UNIT_BOX}
      material={material}
      position={toSceneVec(at)}
      scale={toSceneSize(size)}
      castShadow={cast}
      receiveShadow={receive}
    />
  );
}

/** Box with rounded edges (cushions, mattresses, shells). */
export function SoftBlock({
  at,
  size,
  radius,
  material,
  cast = true,
  receive = true,
}: Common & { at: Vec3; size: Vec3; radius: number }) {
  const r = Math.min(radius, size[0] / 2, size[1] / 2, size[2] / 2);
  return (
    <RoundedBox
      args={toSceneSize(size)}
      radius={r}
      smoothness={3}
      position={toSceneVec(at)}
      material={material}
      castShadow={cast}
      receiveShadow={receive}
    />
  );
}

/** Vertical cylinder standing on the floor point `at`, from z0 to z1. */
export function Post({
  at,
  z0,
  z1,
  radius,
  material,
  cast = true,
}: Common & { at: Vec2; z0: number; z1: number; radius: number }) {
  return (
    <mesh
      geometry={UNIT_CYLINDER}
      material={material}
      position={toScene(at, (z0 + z1) / 2)}
      scale={[radius, Math.max(1e-4, z1 - z0), radius]}
      castShadow={cast}
      receiveShadow
    />
  );
}

/** Cylinder between two points (tubes, rails, frames). */
export function Bar({
  from,
  to,
  radius,
  material,
  cast = true,
}: Common & { from: Vec3; to: Vec3; radius: number }) {
  const t = barTransform(from, to);
  return (
    <mesh
      geometry={UNIT_CYLINDER}
      material={material}
      position={t.position}
      quaternion={t.quaternion}
      scale={[radius, t.length, radius]}
      castShadow={cast}
    />
  );
}

/** Sphere (or ellipsoid with `scale`). */
export function Ball({
  at,
  radius,
  material,
  cast = true,
  stretch = [1, 1, 1],
}: Common & { at: Vec3; radius: number; stretch?: Vec3 }) {
  const s = toSceneSize(stretch);
  return (
    <mesh
      geometry={UNIT_SPHERE}
      material={material}
      position={toSceneVec(at)}
      scale={[radius * s[0], radius * s[1], radius * s[2]]}
      castShadow={cast}
      receiveShadow
    />
  );
}

/** Wheel: a short cylinder whose axle lies along local x (`axis: 'x'`) or y. */
export function Wheel({
  at,
  radius,
  width,
  axis,
  material,
}: Common & { at: Vec3; radius: number; width: number; axis: 'x' | 'y' }) {
  const half = width / 2;
  const from: Vec3 = axis === 'x' ? [at[0] - half, at[1], at[2]] : [at[0], at[1] - half, at[2]];
  const to: Vec3 = axis === 'x' ? [at[0] + half, at[1], at[2]] : [at[0], at[1] + half, at[2]];
  return <Bar from={from} to={to} radius={radius} material={material} />;
}
