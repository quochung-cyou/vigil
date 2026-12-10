/**
 * An organisation's care homes at night, as lit miniatures built from each
 * apartment's map document (careHomes.ts): its walls, its rooms glowing with
 * what the apartment reports, its windows lit the same. Hover an apartment
 * for its name and state; click a home to open it.
 *
 * Performance: every wall of every home is one instanced mesh, every window
 * pane another; alarm panes and floors pulse in useFrame from preallocated
 * colours, with no allocation per frame and no material or light toggles.
 */
import { useFrame } from '@react-three/fiber';
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import {
  Color,
  DoubleSide,
  type InstancedMesh,
  type Mesh,
  type MeshStandardMaterial,
  Object3D,
  Shape,
  ShapeGeometry,
} from 'three';
import type { Vec2, Vec3 } from '@/lib/vec';
import { FLOOR_ROTATION, toScene, yawToScene, type SceneVec3 } from '@/scene/coords';
import { SceneCanvas } from '@/scene/SceneCanvas';
import { StageCameraRig } from '@/scene/camera/StageCameraRig';
import { StageLights } from '@/scene/env/StageLights';
import { useRenderWhile } from '@/scene/frame/useRenderWhile';
import { LabelLayer, StageLabel, type LabelTone } from '@/scene/labels/LabelLayer';
import { extentOf, type ApartmentModel, type HomeModel, type WindowState } from './careHomes';

/** Light colours: warm interior, amber attention, red alarm, unlit, and a neutral pane while being set up. */
const LIGHT: Record<WindowState, string> = {
  dark: '#1b2230',
  pending: '#aeb7c8',
  occupied: '#ffcf87',
  attention: '#ffb02e',
  alarm: '#ff4b3e',
};
/** How strongly a room floor glows in each state (a faint floor while being set up). */
const GLOW: Record<WindowState, number> = {
  dark: 0,
  pending: 0.12,
  occupied: 0.35,
  attention: 0.7,
  alarm: 0.9,
};
/** Wall colours: one for the night scene, lighter for an apartment being set up so the block stays legible. */
const WALL: Record<WindowState, string> = {
  dark: '#3b3b44',
  pending: '#8d93a1',
  occupied: '#3b3b44',
  attention: '#3b3b44',
  alarm: '#3b3b44',
};
const FLOOR = '#15171d';

/** Assembly timing [D]: each apartment's walls rise over RISE_S, the next one STAGGER_S later. */
const RISE_S = 0.9;
const STAGGER_S = 0.25;
const ROBOT_DROP_M = 3;
const ROBOT_SIZE: SceneVec3 = [0.18, 0.24, 0.18];

/** Assembly progress of apartment `k` at `t` s after the start, eased (1 when not assembling). */
function rise(t: number | null, k: number): number {
  if (t === null) return 1;
  const p = Math.min(1, Math.max(0, (t - k * STAGGER_S) / RISE_S));
  return 1 - (1 - p) ** 3;
}

function Walls({ homes, assemble }: { homes: readonly HomeModel[]; assemble: boolean }) {
  const walls = useMemo(
    () =>
      homes.flatMap((h) =>
        h.apartments.flatMap((a, k) => a.walls.map((w) => ({ w, k, state: a.state }))),
      ),
    [homes],
  );
  const mesh = useRef<InstancedMesh>(null);
  const scratch = useMemo(() => new Object3D(), []);
  const start = useRef<number | null>(null);
  const done = useRef(!assemble);
  const place = useMemo(
    () => (m: InstancedMesh, t: number | null) => {
      let all = true;
      walls.forEach(({ w, k }, i) => {
        const p = rise(t, k);
        if (p < 1) all = false;
        const h = Math.max(0.001, w.height * p);
        scratch.position.set(...toScene(w.centre, h / 2));
        scratch.rotation.set(0, yawToScene(w.angle), 0);
        scratch.scale.set(w.length, h, w.thickness);
        scratch.updateMatrix();
        m.setMatrixAt(i, scratch.matrix);
      });
      m.instanceMatrix.needsUpdate = true;
      return all;
    },
    [walls, scratch],
  );
  useLayoutEffect(() => {
    const m = mesh.current;
    if (!m) return;
    walls.forEach(({ state }, i) => m.setColorAt(i, new Color(WALL[state])));
    if (m.instanceColor) m.instanceColor.needsUpdate = true;
    place(m, assemble ? 0 : null);
  }, [place, assemble, walls]);
  useFrame(({ clock }) => {
    const m = mesh.current;
    if (!m || done.current) return;
    start.current ??= clock.elapsedTime;
    done.current = place(m, clock.elapsedTime - start.current);
  });
  if (walls.length === 0) return null;
  return (
    <instancedMesh ref={mesh} args={[undefined, undefined, walls.length]}>
      <boxGeometry args={[1, 1, 1]} />
      {/* White base: each wall's own colour comes from its instance colour (WALL by state). */}
      <meshStandardMaterial color="#ffffff" roughness={0.85} />
    </instancedMesh>
  );
}

function Windows({ homes }: { homes: readonly HomeModel[] }) {
  const panes = useMemo(
    () =>
      homes.flatMap((h) =>
        h.apartments.flatMap((a) => a.windows.map((w) => ({ w, state: a.state }))),
      ),
    [homes],
  );
  const mesh = useRef<InstancedMesh>(null);
  const base = useMemo(() => panes.map((p) => new Color(LIGHT[p.state])), [panes]);
  const alarmIdx = useMemo(
    () => panes.flatMap((p, i) => (p.state === 'alarm' ? [i] : [])),
    [panes],
  );
  const scratch = useMemo(() => new Color(), []);
  useLayoutEffect(() => {
    const m = mesh.current;
    if (!m) return;
    const o = new Object3D();
    panes.forEach(({ w }, i) => {
      o.position.set(...toScene(w.centre, w.z));
      o.rotation.set(0, yawToScene(w.angle), 0);
      o.scale.set(w.width, w.height, 1);
      o.updateMatrix();
      m.setMatrixAt(i, o.matrix);
      m.setColorAt(i, base[i] as Color);
    });
    m.instanceMatrix.needsUpdate = true;
    if (m.instanceColor) m.instanceColor.needsUpdate = true;
  }, [panes, base]);
  useFrame(({ clock }) => {
    const m = mesh.current;
    if (!m || alarmIdx.length === 0) return;
    const k = 0.55 + 0.45 * Math.sin(clock.elapsedTime * 4);
    for (const i of alarmIdx) {
      scratch.copy(base[i] as Color).multiplyScalar(k);
      m.setColorAt(i, scratch);
    }
    if (m.instanceColor) m.instanceColor.needsUpdate = true;
  });
  if (panes.length === 0) return null;
  return (
    <instancedMesh ref={mesh} args={[undefined, undefined, panes.length]}>
      <planeGeometry args={[1, 1]} />
      <meshBasicMaterial toneMapped={false} side={DoubleSide} />
    </instancedMesh>
  );
}

/** A claimed robot on its dock (the mount its map document gives), dropping in once the walls are up. */
function Robot({ at, k, assemble }: { at: Vec2; k: number; assemble: boolean }) {
  const ref = useRef<Mesh>(null);
  const start = useRef<number | null>(null);
  const rest = ROBOT_SIZE[1] / 2;
  useFrame(({ clock }) => {
    const m = ref.current;
    if (!m || !assemble) return;
    start.current ??= clock.elapsedTime;
    // After this apartment's walls: the same easing, one rise later.
    const p = rise(clock.elapsedTime - start.current - RISE_S, k);
    m.position.y = rest + ROBOT_DROP_M * (1 - p);
  });
  return (
    <mesh ref={ref} position={toScene(at, assemble ? rest + ROBOT_DROP_M : rest)}>
      <cylinderGeometry args={[ROBOT_SIZE[0], ROBOT_SIZE[2], ROBOT_SIZE[1], 20]} />
      <meshStandardMaterial color="#9fd8e6" emissive="#5fb8cc" emissiveIntensity={0.6} />
    </mesh>
  );
}

/** One apartment's room floors, glowing with its state; an unmapped one is a faint plot. */
function Apartment({
  a,
  onHover,
  onSelect,
}: {
  a: ApartmentModel;
  onHover: (a: ApartmentModel | null) => void;
  onSelect: () => void;
}) {
  const geometry = useMemo(
    () =>
      new ShapeGeometry(
        a.floors.map((poly) => {
          const s = new Shape();
          poly.forEach(([x, y], i) => (i === 0 ? s.moveTo(x, y) : s.lineTo(x, y)));
          s.closePath();
          return s;
        }),
      ),
    [a.floors],
  );
  useEffect(() => () => geometry.dispose(), [geometry]);
  const material = useRef<MeshStandardMaterial>(null);
  useFrame(({ clock }) => {
    const m = material.current;
    if (!m || a.state !== 'alarm') return;
    m.emissiveIntensity = GLOW.alarm * (0.55 + 0.45 * Math.sin(clock.elapsedTime * 4));
  });
  return (
    <mesh
      geometry={geometry}
      rotation={FLOOR_ROTATION}
      position={[0, 0.02, 0]}
      onPointerOver={(e) => {
        e.stopPropagation();
        document.body.style.cursor = 'pointer';
        onHover(a);
      }}
      onPointerOut={() => {
        document.body.style.cursor = '';
        onHover(null);
      }}
      onClick={(e) => {
        e.stopPropagation();
        onSelect();
      }}
    >
      <meshStandardMaterial
        ref={material}
        color={FLOOR}
        emissive={LIGHT[a.state]}
        emissiveIntensity={a.mapped ? GLOW[a.state] : GLOW[a.state] * 0.4}
        transparent={!a.mapped}
        opacity={a.mapped ? 1 : 0.5}
        roughness={0.9}
      />
    </mesh>
  );
}

function Home({
  home,
  assemble,
  onHover,
  onSelect,
}: {
  home: HomeModel;
  assemble: boolean;
  onHover: (a: ApartmentModel | null) => void;
  onSelect: (siteId: string) => void;
}) {
  const [x0, y0, x1, y1] = home.bounds;
  return (
    <group>
      {home.apartments.map((a, k) => (
        <group key={a.apartmentId}>
          <Apartment a={a} onHover={onHover} onSelect={() => onSelect(home.siteId)} />
          {a.dock ? <Robot at={a.dock} k={k} assemble={assemble} /> : null}
          <StageLabel
            position={[a.centre[0], a.centre[1], LABEL_Z_M]}
            title={a.label}
            caption={a.mapped ? a.caption : `${a.caption} · not mapped yet`}
            tone={LABEL_TONE[a.state]}
            priority={LABEL_PRIORITY[a.state]}
          />
        </group>
      ))}
      <StageLabel
        position={[(x0 + x1) / 2, y1 + 1.2, LABEL_Z_M + 0.4]}
        title={home.name}
        caption="Click the building to open this care home"
        pinned
        priority={10}
      />
      {/* The plot under the home, so it reads as one building. */}
      <mesh rotation={FLOOR_ROTATION} position={toScene([(x0 + x1) / 2, (y0 + y1) / 2], 0.005)}>
        <planeGeometry args={[x1 - x0 + 1.2, y1 - y0 + 1.2]} />
        <meshStandardMaterial color="#1a1c22" roughness={1} />
      </mesh>
    </group>
  );
}

export interface CareHomesSceneProps {
  homes: readonly HomeModel[];
  onSelect: (siteId: string) => void;
  /** Onboarding: the walls rise apartment by apartment, then the robots drop onto their docks. */
  assemble?: boolean;
  /** A card beside other content (onboarding), not the page's main stage: render on demand. */
  card?: boolean;
  /** Accessible description of what the scene shows. */
  label?: string;
}

/** [D] Label anchors above the walls, and the top of the framed shot, metres. */
const LABEL_Z_M = 2.6;
const FRAME_TOP_M = 3;
const LABEL_TONE: Record<WindowState, LabelTone> = {
  dark: 'muted',
  pending: 'default',
  occupied: 'default',
  attention: 'accent',
  alarm: 'alert',
};
/** Alarms win a label slot first, then what needs attention. */
const LABEL_PRIORITY: Record<WindowState, number> = {
  dark: 0,
  pending: 1,
  occupied: 1,
  attention: 3,
  alarm: 5,
};
const noHover = () => {};

const CARE_LABEL =
  "The organisation's care homes at night, drawn from each apartment's map: lit rooms and windows are apartments, amber needs attention, red is an alarm";

/** An on-demand canvas keeps rendering only while something moves (walls rising, an alarm pulsing). */
function KeepRendering({ active }: { active: boolean }) {
  useRenderWhile(active);
  return null;
}

export function CareHomesScene({
  homes,
  onSelect,
  assemble = false,
  card = false,
  label = CARE_LABEL,
}: CareHomesSceneProps) {
  const { centre, span } = useMemo(() => extentOf(homes), [homes]);
  // The shot: every home's footprint up to wall height, in world metres (the stage kit frames it).
  const frame = useMemo<Vec3[]>(
    () =>
      homes.flatMap((h) => {
        const [x0, y0, x1, y1] = h.bounds;
        return [
          [x0, y0, 0],
          [x1, y1, 0],
          [x0, y1, FRAME_TOP_M],
          [x1, y0, FRAME_TOP_M],
        ] as Vec3[];
      }),
    [homes],
  );
  const apartments = homes.flatMap((h) => h.apartments);
  const total = RISE_S * 2 + STAGGER_S * apartments.length + 0.5;
  const [assembling, setAssembling] = useState(assemble);
  useEffect(() => {
    if (!assemble) return;
    const id = setTimeout(() => setAssembling(false), total * 1000);
    return () => clearTimeout(id);
  }, [assemble, total]);
  const pulsing = apartments.some((a) => a.state === 'alarm');
  const target = toScene(centre, 0);
  return (
    <SceneCanvas
      label={label}
      shadows={false}
      fx={{ aoRadius: 0.3, bloom: 1.1 }}
      frameloop={card ? 'demand' : 'always'}
    >
      <StageCameraRig frame={frame} scale="building" />
      <StageLights
        target={[centre[0], centre[1], 0]}
        radius={span / 2}
        mode="night"
        shadows={false}
      />
      {card ? <KeepRendering active={assembling || pulsing} /> : null}
      <mesh rotation={FLOOR_ROTATION} position={[target[0], 0, target[2]]}>
        <planeGeometry args={[span * 4 + 40, span * 4 + 40]} />
        <meshStandardMaterial color="#0b0d12" roughness={1} />
      </mesh>
      <LabelLayer>
        <Walls homes={homes} assemble={assemble} />
        <Windows homes={homes} />
        {homes.map((h) => (
          <Home key={h.siteId} home={h} assemble={assemble} onHover={noHover} onSelect={onSelect} />
        ))}
      </LabelLayer>
    </SceneCanvas>
  );
}
