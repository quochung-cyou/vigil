import { useEffect, useMemo } from 'react';
import {
  BufferAttribute,
  BufferGeometry,
  DoubleSide,
  LineBasicMaterial,
  Matrix4,
  MeshBasicMaterial,
  Vector3,
} from 'three';
import type { RegisteredSensor, SiteMap } from '@/data/contract';
import { fixedSensorField } from '@/data/hardware/assembly';
import { useHardwareAssembly } from '@/data/hardware/hardwareStore';
import { toSceneDir, toSceneVec } from '@/scene/coords';
import { PALETTE } from '@/scene/materials/palette';
import { createBeamMaterial } from './beamMaterial';
import {
  cellOutline,
  coverageVolume,
  footprint,
  occludersOf,
  surfaceCells,
  type Cell,
  type Field,
  type Occluders,
} from './coverage';
import { imageBasis } from './frustumGeometry';

/** Peak opacity of the coverage volume at the lens, as the Twin's camera volume [D]. */
const VOLUME_OPACITY = 0.22;
/** Opacity of the seen and the hidden floor [D]: readable over the occupancy grid. */
const SEEN_OPACITY = 0.38;
const HIDDEN_OPACITY = 0.5;
/** Above the surface, clear of the grid and the furniture tops (m) [D]. */
const LIFT_M = 0.006;

/** One quad per cell, at the surface height, in scene coordinates. */
function cellQuads(cells: readonly Cell[], step: number): BufferGeometry {
  const h = step / 2;
  const pos = new Float32Array(cells.length * 18);
  cells.forEach((c, i) => {
    const z = c.z + LIFT_M;
    const corner = (dx: number, dy: number) => toSceneVec([c.x + dx, c.y + dy, z]);
    const [a, b, cc, d] = [corner(-h, -h), corner(h, -h), corner(h, h), corner(-h, h)];
    pos.set([...a, ...b, ...cc, ...a, ...cc, ...d], i * 18);
  });
  const g = new BufferGeometry();
  g.setAttribute('position', new BufferAttribute(pos, 3));
  return g;
}

/** Outline segments (map frame, `cellOutline`) lifted with the cells, in scene coordinates. */
function outline(segments: readonly number[]): BufferGeometry {
  const pos = new Float32Array(segments.length);
  for (let k = 0; k + 2 < segments.length; k += 3) {
    pos.set(
      toSceneVec([segments[k] ?? 0, segments[k + 1] ?? 0, (segments[k + 2] ?? 0) + LIFT_M]),
      k,
    );
  }
  const g = new BufferGeometry();
  g.setAttribute('position', new BufferAttribute(pos, 3));
  return g;
}

function Coverage({
  sensor,
  field,
  occluders,
  cells,
  step,
}: {
  sensor: RegisteredSensor;
  field: Field;
  occluders: Occluders;
  cells: readonly Cell[];
  step: number;
}) {
  const parts = useMemo(() => {
    const basis = imageBasis(sensor.axis, sensor.right, sensor.down);
    const { seen, hidden } = footprint(sensor.position, basis, field, occluders, cells);
    const v = coverageVolume(sensor.position, basis, field, occluders);
    let volume: { geometry: BufferGeometry; matrix: Matrix4 } | null = null;
    if (v) {
      const g = new BufferGeometry();
      g.setAttribute('position', new BufferAttribute(v.positions, 3));
      g.computeVertexNormals();
      const col = (d: readonly [number, number, number]) =>
        new Vector3(...toSceneDir([d[0], d[1], d[2]])).multiplyScalar(v.length);
      const matrix = new Matrix4()
        .makeBasis(col(basis.right), col(basis.forward), col(basis.up))
        .setPosition(...toSceneVec(sensor.position));
      volume = { geometry: g, matrix };
    }
    return {
      seen: cellQuads(seen, step),
      edge: outline(cellOutline(seen, step)),
      hidden: cellQuads(hidden, step),
      volume,
    };
  }, [sensor, field, occluders, cells, step]);
  const materials = useMemo(() => {
    const beam = createBeamMaterial(PALETTE.sensor, 1.2, 0);
    (beam.uniforms.uOpacity as { value: number }).value = VOLUME_OPACITY;
    const flat = (color: string, opacity: number) =>
      new MeshBasicMaterial({
        color,
        transparent: true,
        opacity,
        depthWrite: false,
        side: DoubleSide,
      });
    return {
      beam,
      seen: flat(PALETTE.sensor, SEEN_OPACITY),
      edge: new LineBasicMaterial({ color: PALETTE.sensor, transparent: true, depthWrite: false }),
      hidden: flat(PALETTE.fabricDark, HIDDEN_OPACITY),
    };
  }, []);
  useEffect(
    () => () => {
      parts.seen.dispose();
      parts.edge.dispose();
      parts.hidden.dispose();
      parts.volume?.geometry.dispose();
    },
    [parts],
  );
  useEffect(
    () => () => {
      materials.beam.dispose();
      materials.seen.dispose();
      materials.edge.dispose();
      materials.hidden.dispose();
    },
    [materials],
  );
  return (
    <group>
      <mesh geometry={parts.seen} material={materials.seen} renderOrder={1} />
      <lineSegments geometry={parts.edge} material={materials.edge} renderOrder={1} />
      <mesh geometry={parts.hidden} material={materials.hidden} renderOrder={1} />
      {parts.volume ? (
        <mesh
          geometry={parts.volume.geometry}
          material={materials.beam}
          matrix={parts.volume.matrix}
          matrixAutoUpdate={false}
          frustumCulled={false}
          renderOrder={2}
        />
      ) : null}
    </group>
  );
}

/**
 * What each registered sensor covers on the robot's map: the floor and
 * furniture tops it sees from its registered pose (tinted), those inside its
 * field that a wall or a piece of furniture hides (grey), and the volume of
 * its field cut where it meets them, from the device's own field of view and
 * range in vigil-hw's assembly. A sensor that is not registered is not in
 * `sensors`, so it draws nothing; nor does a sensor with no field fixed in a
 * room (the robot's own), nor anything before the assembly has loaded.
 */
export function SensorCoverage({
  map,
  sensors,
}: {
  map: SiteMap;
  sensors: readonly RegisteredSensor[];
}) {
  const { assembly } = useHardwareAssembly();
  const occluders = useMemo(() => occludersOf(map), [map]);
  const surface = useMemo(() => surfaceCells(map, occluders), [map, occluders]);
  if (!assembly) return null;
  return (
    <>
      {sensors.map((s) => {
        const field = fixedSensorField(assembly, s.kind);
        return field ? (
          <Coverage
            key={s.sensorId}
            sensor={s}
            field={field}
            occluders={occluders}
            cells={surface.cells}
            step={surface.step}
          />
        ) : null;
      })}
    </>
  );
}
