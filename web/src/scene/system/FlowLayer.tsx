/**
 * The recorded calls on their physical paths. Every flow (data/system/
 * systemModel) is drawn leg by leg between anchors on the hardware: cables
 * as tubes, board traces as copper lines, hops on the die as arcs, radio
 * links as dashed arcs (the robot's and the pendant's follow them as they
 * move). Each recorded call (calls.json) is one particle: it leaves at its
 * link's scheduled rate in recorded order, takes the same time on every leg
 * (TRAVEL_S for the whole path, slowed to be seen), is coloured by that
 * call's measured round trip, and flashes its process block when it
 * arrives. One InstancedMesh for every particle; lines are rewritten in
 * place each frame from preallocated buffers.
 */
import { useFrame, useThree } from '@react-three/fiber';
import { useEffect, useMemo, useRef, useState } from 'react';
import {
  BufferAttribute,
  BufferGeometry,
  CatmullRomCurve3,
  Color,
  LineBasicMaterial,
  LineDashedMaterial,
  Line as ThreeLine,
  Object3D,
  TubeGeometry,
  Vector3,
  type InstancedMesh,
  type Material,
  type PerspectiveCamera,
} from 'three';
import { inFlight, roundTripLevel, slotsFor, type InFlight } from '@/data/qnx/qnxDerive';
import type { TimedLink } from '@/data/qnx/qnxEvidence';
import type { Flow, Leg } from '@/data/system/systemModel';
import { anchorKey, FAST_COLOR, SLOW_COLOR, TRAVEL_S } from './anchors';
import { UNIT_SPHERE } from '@/scene/materials/geometries';
import { alongPolyline, legAt, legRoute } from './flowPath';
import { ECALL_COLOR, WIFI_COLOR, type SystemMaterials } from './useSystemMaterials';

/** Particle size on screen, pixels [D]. */
const PARTICLE_PX = 4.5;
const MAX_POINTS = 16;
/** Cable radius [D]: a ceiling run, and the short ribbons inside a device. */
const CABLE_RADIUS_M = 0.0025;
const RIBBON_RADIUS_M = 0.0006;

interface LegLine {
  leg: Leg;
  points: Vector3[];
  n: number;
  line: ThreeLine;
}

interface FlowState {
  flow: Flow;
  legs: LegLine[];
  ready: boolean;
  slots: number;
}

function lineMaterial(leg: Leg, m: SystemMaterials): Material {
  if (leg.kind === 'radio') {
    return new LineDashedMaterial({
      color: new Color(leg.medium.includes('869') ? ECALL_COLOR : WIFI_COLOR).multiplyScalar(1.6),
      dashSize: 0.08,
      gapSize: 0.06,
      transparent: true,
      opacity: 0.9,
      toneMapped: false,
    });
  }
  // Below the bloom threshold: on the die six arcs share a few millimetres and would melt into one glow.
  if (leg.kind === 'die') return new LineBasicMaterial({ color: new Color('#b9a8ff').multiplyScalar(0.85), toneMapped: false });
  if (leg.kind === 'trace') return new LineBasicMaterial({ color: m.copperTrace.color.clone().multiplyScalar(1.1), toneMapped: false });
  return new LineBasicMaterial({ color: '#4b4d55', transparent: true, opacity: 0.0 });
}

function buildState(flows: readonly Flow[], calls: readonly TimedLink[], m: SystemMaterials): FlowState[] {
  return flows.map((flow) => {
    const legs = flow.legs.map((leg): LegLine => {
      const geometry = new BufferGeometry();
      geometry.setAttribute('position', new BufferAttribute(new Float32Array(MAX_POINTS * 3), 3));
      geometry.setDrawRange(0, 0);
      const line = new ThreeLine(geometry, lineMaterial(leg, m));
      line.frustumCulled = false;
      return { leg, points: [], n: 0, line };
    });
    const link = flow.timed !== null ? calls[flow.timed] : undefined;
    return { flow, legs, ready: false, slots: link ? slotsFor(link.ratePerS, TRAVEL_S) : 0 };
  });
}

/** A static cable as a tube, built once both ends are known. */
function Cable({ points, material, radius }: { points: Vector3[]; material: Material; radius: number }) {
  const geometry = useMemo(() => {
    const curve = new CatmullRomCurve3(points, false, 'catmullrom', 0.1);
    return new TubeGeometry(curve, Math.max(24, points.length * 12), radius, 6, false);
  }, [points, radius]);
  useEffect(() => () => geometry.dispose(), [geometry]);
  return <mesh geometry={geometry} material={material} castShadow />;
}

export interface FlowLayerProps {
  flows: readonly Flow[];
  calls: readonly TimedLink[];
  /** Anchor key → the object at that anchor (parts and process blocks register themselves). */
  registry: Map<string, Object3D>;
  /** Scene height of the ceiling (cables run under it). */
  ceilingY: number;
  materials: SystemMaterials;
  /** Anchor keys of things that move (the robot, the pendant): their legs are recomputed every frame. */
  moving: (key: string) => boolean;
}

const a = new Vector3();
const b = new Vector3();
const p = new Vector3();
const dummy = new Object3D();
const slot: InFlight = { call: 0, progress: 0 };

export function FlowLayer({ flows, calls, registry, ceilingY, materials, moving }: FlowLayerProps) {
  const state = useMemo(() => buildState(flows, calls, materials), [flows, calls, materials]);
  useEffect(
    () => () => {
      for (const f of state)
        for (const l of f.legs) {
          l.line.geometry.dispose();
          (l.line.material as Material).dispose();
        }
    },
    [state],
  );
  const [cables, setCables] = useState<{ key: string; points: Vector3[] }[]>([]);
  const cablesBuilt = useRef(false);
  const mesh = useRef<InstancedMesh>(null);
  const total = state.reduce((s, f) => s + f.slots, 0);
  const colors = useMemo(
    () => ({
      fast: new Color(FAST_COLOR).multiplyScalar(1.7),
      slow: new Color(SLOW_COLOR).multiplyScalar(1.9),
      scratch: new Color(),
    }),
    [],
  );
  const camera = useThree((s) => s.camera) as PerspectiveCamera;
  const height = useThree((s) => s.size.height);

  useEffect(() => {
    const m = mesh.current;
    if (!m) return;
    for (let i = 0; i < total; i++) m.setColorAt(i, colors.fast);
    if (m.instanceColor) m.instanceColor.needsUpdate = true;
  }, [total, colors]);

  useFrame(({ clock }) => {
    const t = clock.elapsedTime;
    // Routes: static legs once, moving ones every frame.
    for (const f of state) {
      let ok = true;
      for (const l of f.legs) {
        const ka = anchorKey(l.leg.from);
        const kb = anchorKey(l.leg.to);
        if (f.ready && !moving(ka) && !moving(kb)) continue;
        const oa = registry.get(ka);
        const ob = registry.get(kb);
        if (!oa || !ob) {
          ok = false;
          continue;
        }
        oa.getWorldPosition(a);
        ob.getWorldPosition(b);
        l.n = legRoute(l.leg.kind, a, b, ceilingY, l.points);
        const attr = l.line.geometry.getAttribute('position') as BufferAttribute;
        for (let i = 0; i < l.n && i < MAX_POINTS; i++) {
          const v = l.points[i] as Vector3;
          attr.setXYZ(i, v.x, v.y, v.z);
        }
        attr.needsUpdate = true;
        l.line.geometry.setDrawRange(0, Math.min(l.n, MAX_POINTS));
        l.line.geometry.computeBoundingSphere();
        if (l.leg.kind === 'radio') l.line.computeLineDistances();
      }
      f.ready = ok;
    }
    // Cables join fixed devices only: drawn as tubes once all their ends are known.
    const cableLegs = state.flatMap((f) => f.legs.filter((l) => l.leg.kind === 'cable').map((l) => ({ f, l })));
    if (!cablesBuilt.current && cableLegs.every(({ l }) => l.n > 0)) {
      cablesBuilt.current = true;
      setCables(
        cableLegs.map(({ f, l }) => ({
          key: `${f.flow.id}:${anchorKey(l.leg.from)}`,
          points: l.points.slice(0, l.n).map((v) => v.clone()),
        })),
      );
    }

    // Calls in flight.
    const m = mesh.current;
    if (!m) return;
    const pxToWorld = (2 * Math.tan((camera.fov * Math.PI) / 360)) / Math.max(1, height);
    let i = 0;
    for (const f of state) {
      const link = f.flow.timed !== null ? calls[f.flow.timed] : undefined;
      for (let j = 0; j < f.slots; j++, i++) {
        if (!link || !f.ready || !inFlight(link.ratePerS, link.count, TRAVEL_S, t, j, slot)) {
          dummy.scale.setScalar(0);
        } else {
          const { leg, t: along } = legAt(slot.progress, f.legs.length);
          const l = f.legs[leg] as LegLine;
          alongPolyline(l.points, l.n, along, p);
          dummy.position.copy(p);
          dummy.scale.setScalar(Math.max(1e-5, camera.position.distanceTo(p) * pxToWorld * PARTICLE_PX * 0.5));
          const level = roundTripLevel(link.roundTripUs[slot.call] ?? 0);
          colors.scratch.copy(colors.fast).lerp(colors.slow, level);
          // On the die the calls crowd a few millimetres: no bloom there, or they melt into one glow.
          if (l.leg.kind === 'die') colors.scratch.multiplyScalar(0.5);
          m.setColorAt(i, colors.scratch);
        }
        dummy.updateMatrix();
        m.setMatrixAt(i, dummy.matrix);
      }
    }
    m.instanceMatrix.needsUpdate = true;
    if (m.instanceColor) m.instanceColor.needsUpdate = true;
  });

  return (
    <>
      {state.flatMap((f) =>
        f.legs.filter((l) => l.leg.kind !== 'cable').map((l, k) => <primitive key={`${f.flow.id}:${k}`} object={l.line} />),
      )}
      {cables.map((c) => (
        <Cable
          key={c.key}
          points={c.points}
          material={c.points.length > 3 ? materials.cable : materials.ribbon}
          radius={c.points.length > 3 ? CABLE_RADIUS_M : RIBBON_RADIUS_M}
        />
      ))}
      {total > 0 ? (
        <instancedMesh ref={mesh} args={[UNIT_SPHERE, materials.particle, total]} frustumCulled={false} />
      ) : null}
    </>
  );
}
