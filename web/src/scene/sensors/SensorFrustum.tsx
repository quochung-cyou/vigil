import { useEffect, useMemo } from 'react';
import { BufferAttribute, BufferGeometry, Matrix4, Vector3 } from 'three';
import type { SensorSpec } from '@/data/contract';
import { pointInPolygon } from '@/lib/geometry2d';
import type { Vec2 } from '@/lib/vec';
import { toSceneDir, toSceneVec } from '@/scene/coords';
import { PALETTE } from '@/scene/materials/palette';
import { createBeamMaterial } from './beamMaterial';
import { frustumCorners, frustumVolume } from './frustumGeometry';

/** Peak opacity of the field-of-view volume at the lens [D]: present, never in the way. */
const VOLUME_OPACITY = 0.22;

/**
 * Camera field of view as a soft volume: the pyramid from the lens to where
 * its corner rays meet the floor or the walls of the camera's room, glowing
 * at the lens and fading out along the axis and toward its faces (the radar
 * beams' shader, without their sweep). No outlines, so it reads as light,
 * not as wireframe.
 */
export function SensorFrustum({
  sensor,
  rooms,
}: {
  sensor: SensorSpec;
  rooms: readonly { polygon: Vec2[] }[];
}) {
  const room = useMemo(
    () => rooms.find((r) => pointInPolygon([sensor.mount[0], sensor.mount[1]], r.polygon))?.polygon,
    [rooms, sensor.mount],
  );
  const { geometry, matrix } = useMemo(() => {
    const corners = frustumCorners(sensor.mount, sensor.axis, sensor.fovDeg, sensor.rangeM, room);
    const v = frustumVolume(
      sensor.mount,
      sensor.axis,
      corners.map((c) => c.point),
    );
    const g = new BufferGeometry();
    g.setAttribute('position', new BufferAttribute(v.positions, 3));
    g.computeVertexNormals();
    // Local (right, along, up) × length, at the lens, in scene coordinates.
    const col = (d: readonly [number, number, number]) =>
      new Vector3(...toSceneDir([d[0], d[1], d[2]])).multiplyScalar(v.length);
    const m = new Matrix4()
      .makeBasis(col(v.basis.right), col(v.basis.forward), col(v.basis.up))
      .setPosition(...toSceneVec(sensor.mount));
    return { geometry: g, matrix: m };
  }, [sensor, room]);
  const material = useMemo(() => {
    const m = createBeamMaterial(PALETTE.sensor, 1.2, 0);
    (m.uniforms.uOpacity as { value: number }).value = VOLUME_OPACITY;
    return m;
  }, []);
  useEffect(
    () => () => {
      geometry.dispose();
      material.dispose();
    },
    [geometry, material],
  );
  return (
    <mesh
      geometry={geometry}
      material={material}
      matrix={matrix}
      matrixAutoUpdate={false}
      frustumCulled={false}
      renderOrder={2}
    />
  );
}
