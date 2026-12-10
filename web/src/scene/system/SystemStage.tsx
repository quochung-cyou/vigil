/**
 * The System page's one stage: the Twin's apartment (scene/stage) with the
 * real devices installed where they are, the software on their SoCs and
 * the recorded calls on their physical paths. The camera moves from the
 * apartment to a device, to its board, to its chip (systemFocus); the
 * enclosure, the robot and the chip's lid open as it goes in.
 *
 * Everything is drawn in the world frame (x east, y north, z up) inside
 * one group that maps it onto three.js (coords.ts); flows are resolved in
 * the scene frame from anchors the parts and process blocks register.
 */
import { useFrame } from '@react-three/fiber';
import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode, type RefObject } from 'react';
import { Object3D, type DirectionalLight, type Group } from 'three';
import type { StaticWorld } from '@/data/feeds/Feed';
import type { TimedLink } from '@/data/qnx/qnxEvidence';
import type { DeviceHardware, HardwareId, Part } from '@/data/system/systemHardware';
import { PI5_CORES } from '@/data/system/systemHardware';
import {
  FOCUS,
  focusDepth,
  facingAzimuth,
  focusNormal,
  inFront,
  focusPoints,
  within,
  type FocusId,
} from '@/data/system/systemFocus';
import { STATE_TEXT } from '@/data/system/componentState';
import type { ComputeId, SystemModel } from '@/data/system/systemModel';
import {
  bayOffset,
  liftedOut,
  pendantInstall,
  robotInstall,
  type Install,
  type StaticInstalls,
} from '@/data/system/systemPlacement';
import type { Vec3 } from '@/lib/vec';
import { damp } from '@/lib/math';
import { preferredAzimuth } from '@/scene/camera/cameraMath';
import { StageCameraRig } from '@/scene/camera/StageCameraRig';
import { FLOOR_ROTATION } from '@/scene/coords';
import { PALETTE } from '@/scene/materials/palette';
import { useSceneFrame } from '@/scene/frame/sceneFrameContext';
import { LabelLayer, StageLabel } from '@/scene/labels/LabelLayer';
import { ApartmentScene } from '@/scene/stage/ApartmentScene';
import { FlowLayer } from './FlowLayer';
import { HardwareModel } from './hardware/HardwareModel';
import { plannedKey, processKey } from './anchors';
import { SocDie } from './SocDie';
import { useSystemView } from './systemViewStore';
import { useSystemMaterials, type SystemMaterials } from './useSystemMaterials';

export interface SystemStageProps {
  world: StaticWorld;
  model: SystemModel;
  calls: readonly TimedLink[];
  hardware: Record<HardwareId, DeviceHardware>;
  /** The device GLBs of the hardware CAD the parts are drawn from, by CAD device id. */
  scenes: Readonly<Record<string, Object3D>>;
  installs: StaticInstalls;
  /** Robot base radius and overall height, metres (hardware export). */
  robotBox: { radius: number; height: number };
}

/** The Twin's overlays this page does not show: it draws the devices themselves. */
const LAYERS = { sensors: false, detections: false, zones: false, path: false, alarms: false, labels: false } as const;

/** Which focus a click on a board or chip goes to (any other part of a device opens the device). */
const PART_FOCUS: Partial<Record<HardwareId, Record<string, FocusId>>> = {
  'room-node': { pi5: 'room-node/board', 'pi5.soc': 'room-node/soc' },
  'robot-compute': { pi5: 'robot/board', 'pi5.soc': 'robot/soc', tms570: 'robot/safety', 'tms570.tms570': 'robot/safety' },
};

/** The level at which a device is opened (its housing, case or the robot's shell). */
const DEVICE_FOCUS: Record<HardwareId, FocusId> = {
  'room-node': 'room-node',
  'ceiling-radar': 'ceiling-radar',
  'robot-compute': 'robot',
  pendant: 'pendant',
};

const COMPUTE_OF: Partial<Record<HardwareId, ComputeId>> = {
  'room-node': 'room-node',
  'robot-compute': 'robot',
};

function apartmentPoints(world: StaticWorld): Vec3[] {
  const h = world.layout.ceilingHeightM;
  return world.layout.rooms.flatMap((r) => r.polygon.flatMap(([x, y]): Vec3[] => [[x, y, 0], [x, y, h]]));
}

/** The camera: the apartment by default, the focused device, board or chip when one is chosen. */
function SystemRig({ world, hardware, installs, robotBox }: SystemStageProps) {
  const focus = useSystemView((s) => s.focus);
  const frame = useSceneFrame();
  const frameAll = useMemo(() => apartmentPoints(world), [world]);
  const azimuth = useMemo(() => preferredAzimuth(world.layout), [world.layout]);
  const [points, setPoints] = useState<{ focus: FocusId; points: Vec3[] | null; azimuth: number } | null>(null);
  // Moving things (the robot, the pendant) are framed where they are when chosen, so the
  // points wait for the first world frame.
  useFrame(() => {
    if (points?.focus === focus) return;
    const now = frame.current;
    if (!now) return;
    const robot = robotInstall(now.robot.position, now.robot.yawRad);
    const resident = now.people.find((p) => p.role === 'Resident');
    const dynamic: Partial<Record<HardwareId, Install>> = {
      ...installs,
      // The bay is framed where the exploded view puts it.
      'robot-compute': liftedOut(robot, azimuth, within(focus, 'robot') ? 1 : 0),
      ...(resident ? { pendant: pendantInstall(resident) } : {}),
    };
    const at = (f: FocusId) => focusPoints(f, hardware, dynamic, { install: robot, ...robotBox }) ?? [];
    const framed = focus === 'robot' ? [...at('robot'), ...at('robot/board'), ...at('robot/safety')] : focusPoints(focus, hardware, dynamic, { install: robot, ...robotBox });
    // A board or chip on a wall is looked at face-on, from inside the apartment only.
    const inRoom = (dir: Vec3) => inFront(framed ?? [], world.layout.rooms, dir);
    setPoints({
      focus,
      points: framed,
      azimuth: focusDepth(focus) >= 2 ? facingAzimuth(focusNormal(focus, hardware, dynamic), azimuth, inRoom) : azimuth,
    });
  });
  const focusPts = points?.focus === focus ? points.points : null;
  const view = points?.focus === focus ? points.azimuth : azimuth;
  return (
    <>
      <StageCameraRig frame={frameAll} focus={focusPts} scale="macro" azimuth={view} />
      <FocusLight points={focusPts} depth={focusDepth(focus)} azimuth={view} />
    </>
  );
}

/**
 * A key light on what the camera is looking at, so a board or chip is lit at
 * night [D]. Always mounted (the light count is part of every shader), dark
 * at the apartment level, and it follows the focus as the camera glides.
 */
function FocusLight({ points, depth, azimuth }: { points: Vec3[] | null; depth: number; azimuth: number }) {
  const light = useRef<DirectionalLight>(null);
  const [aim] = useState(() => new Object3D());
  const goal = useMemo(() => {
    if (!points || points.length === 0) return null;
    const c: Vec3 = [0, 0, 0];
    let r = 0;
    for (const p of points) for (let k = 0; k < 3; k++) c[k] = (c[k] as number) + (p[k] as number) / points.length;
    for (const p of points) r = Math.max(r, Math.hypot(p[0] - c[0], p[1] - c[1], p[2] - c[2]));
    return { c, r: Math.max(r, 0.01) };
  }, [points]);
  useFrame((_, dt) => {
    const l = light.current;
    if (!l) return;
    l.intensity = damp(l.intensity, goal && depth > 0 ? 2.2 : 0, 3, dt);
    if (!goal) return;
    const [x, y, z] = goal.c;
    // From the camera's side, high and a little to the left (scene frame: y up, −world y).
    const a = azimuth + 0.6;
    const d = goal.r * 6;
    l.position.set(x + Math.cos(a) * d, z + d * 1.4, -(y + Math.sin(a) * d));
    aim.position.set(x, z, -y);
    aim.updateMatrixWorld();
  });
  return (
    <>
      <primitive object={aim} />
      <directionalLight ref={light} color={PALETTE.keyLight} intensity={0} target={aim} />
    </>
  );
}

/** An object moved every frame to an install computed from the current world frame. */
function Follow({
  install,
  children,
  groupRef,
}: {
  install: (frame: ReturnType<typeof useSceneFrame>['current']) => Install | null;
  children: ReactNode;
  groupRef?: RefObject<Group>;
}) {
  const frame = useSceneFrame();
  const own = useRef<Group>(null);
  const ref = groupRef ?? own;
  useFrame(() => {
    const g = ref.current;
    if (!g) return;
    const i = install(frame.current);
    g.visible = i !== null;
    if (!i) return;
    g.position.set(i.position[0], i.position[1], i.position[2]);
    g.rotation.set(0, 0, i.yaw);
    if (i.pitch) g.rotateX(i.pitch);
  });
  return <group ref={ref}>{children}</group>;
}

function Static({ install, children }: { install: Install; children: ReactNode }) {
  return (
    <group position={install.position} rotation={[0, 0, install.yaw]}>
      <group rotation={[install.pitch, 0, 0]}>{children}</group>
    </group>
  );
}

interface DeviceProps {
  device: DeviceHardware;
  model: SystemModel;
  materials: SystemMaterials;
  /** The device GLBs of the hardware CAD, by CAD device id. */
  scenes: Readonly<Record<string, Object3D>>;
  focus: FocusId;
  register: (key: string, obj: Object3D | null) => void;
  maxMemoryK: number;
}

function Device({ device, model, materials, scenes, focus, register, maxMemoryK }: DeviceProps) {
  const setHovered = useSystemView((s) => s.setHovered);
  const setFocus = useSystemView((s) => s.setFocus);
  const computer = COMPUTE_OF[device.id];
  const processes = useMemo(
    () => (computer ? model.processes.filter((p) => p.computer === computer) : []),
    [model.processes, computer],
  );
  const unhosted = useMemo(
    () => (computer ? model.unhosted.filter((u) => u.computer === computer) : []),
    [model.unhosted, computer],
  );
  const deviceFocus = DEVICE_FOCUS[device.id];
  // The board framed at the board and chip levels (its id, or its chip's `<board>.<chip>`).
  const framed = FOCUS[focus].device === device.id && focusDepth(focus) >= 2 ? (FOCUS[focus].part ?? '').split('.')[0] : null;
  const opened = useCallback(
    (part: Part) => {
      const inside = within(focus, deviceFocus);
      if (part.kind === 'housing') return inside ? 1 : 0;
      if (part.kind === 'soc') return focus.endsWith('/soc') && inside ? 1 : 0;
      // A framed board stands alone: the device's other parts (the cooler over the SoC) lift away.
      if (framed && part.id !== framed && device.parts.includes(part)) return 1;
      return 0;
    },
    [focus, deviceFocus, framed, device.parts],
  );
  const inside = useCallback(
    (part: Part) =>
      part.kind === 'soc' && part.die && computer ? (
        <SocDie
          computer={computer}
          width={part.die.size[0]}
          depth={part.die.size[1]}
          cores={PI5_CORES}
          processes={processes}
          unhosted={unhosted}
          maxMemoryK={maxMemoryK}
          materials={materials}
          register={register}
        />
      ) : null,
    [computer, processes, unhosted, maxMemoryK, materials, register],
  );
  return (
    <HardwareModel
      parts={device.parts}
      scenes={scenes}
      opened={opened}
      inside={inside}
      idOf={(p) => `part:${device.id}:${p.id}`}
      anchorOf={(p) => `part:${device.id}:${p.id}`}
      register={register}
      onHover={setHovered}
      onSelect={(id) => {
        const partId = id.split(':')[2] ?? '';
        // A board or chip goes to its level; any other part opens its device when it is closed.
        const target = PART_FOCUS[device.id]?.[partId] ?? (within(focus, deviceFocus) ? null : deviceFocus);
        if (target) setFocus(target);
      }}
    />
  );
}

/** The robot's electronics bay rides with the robot; a click target opens it from the apartment. */
function RobotBay({
  props,
  deviceProps,
  groupRef,
  azimuth,
}: {
  props: SystemStageProps;
  deviceProps: Omit<DeviceProps, 'device'>;
  groupRef: RefObject<Group>;
  azimuth: number;
}) {
  const setFocus = useSystemView((s) => s.setFocus);
  const setHovered = useSystemView((s) => s.setHovered);
  const atApartment = deviceProps.focus === 'apartment';
  const open = within(deviceProps.focus, 'robot') ? 1 : 0;
  const bay = useRef<Group>(null);
  const k = useRef(0);
  const frame = useSceneFrame();
  useFrame((_, dt) => {
    const g = bay.current;
    const yaw = frame.current?.robot.yawRad;
    if (!g || yaw === undefined) return;
    k.current = damp(k.current, open, 3, dt);
    // The world-frame offset, turned into the robot's body frame.
    const [ox, oy, oz] = bayOffset(azimuth, k.current);
    const c = Math.cos(-yaw);
    const sn = Math.sin(-yaw);
    g.position.set(c * ox - sn * oy, sn * ox + c * oy, oz);
  });
  return (
    <Follow groupRef={groupRef} install={(f) => (f?.robot ? robotInstall(f.robot.position, f.robot.yawRad) : null)}>
      <group ref={bay}>
        <Device device={props.hardware['robot-compute']} {...deviceProps} />
      </group>
      {atApartment ? (
        <mesh
          position={[0, 0, props.robotBox.height / 2]}
          rotation={[Math.PI / 2, 0, 0]}
          scale={[props.robotBox.radius, props.robotBox.height, props.robotBox.radius]}
          visible={false}
          onClick={(e) => {
            e.stopPropagation();
            setFocus('robot');
          }}
          onPointerOver={(e) => {
            e.stopPropagation();
            setHovered('focus:robot');
          }}
          onPointerOut={() => setHovered(null)}
        >
          <cylinderGeometry args={[1, 1, 1, 16]} />
        </mesh>
      ) : null}
    </Follow>
  );
}

/** Labels for the level being looked at (more labels never pile up: the layer keeps the best). */
function Labels({
  props,
  focus,
  robotRef,
  pendantRef,
  registry,
}: {
  props: SystemStageProps;
  focus: FocusId;
  robotRef: RefObject<Group>;
  pendantRef: RefObject<Group>;
  registry: Map<string, Object3D>;
}) {
  const { installs, world } = props;
  const depth = focusDepth(focus);
  const ceiling = world.layout.ceilingHeightM;
  if (depth === 0) {
    const node = installs['room-node'].position;
    const radar = installs['ceiling-radar'].position;
    return (
      <>
        <StageLabel position={[node[0], node[1], ceiling + 0.08]} title="Room node" caption="Raspberry Pi 5 by design; its QNX 8.0 processes ran in QEMU (x86_64, emulated). Click to open." priority={10} pinned />
        <StageLabel position={[radar[0], radar[1], ceiling + 0.06]} title="Ceiling radar" caption="Acconeer XM125 (A121) above the bed, on the room node's RS-485 link (RP1 UART0)" priority={8} />
        <StageLabel follow={robotRef} offset={[0, 0, props.robotBox.height + 0.1]} title="Robot" caption="Raspberry Pi 5 main computer and TMS570 safety controller. Click to open." priority={9} pinned />
        <StageLabel follow={pendantRef} offset={[0, 0, 0.12]} title="E-Call pendant" caption="TI CC1312R, 869 MHz to the receiver at the room node" priority={7} />
      </>
    );
  }
  return <PartLabels props={props} focus={focus} registry={registry} />;
}

interface LabelEntry {
  key: string;
  follow: RefObject<Object3D>;
  offset?: Vec3;
  title: string;
  caption: string;
  tone: 'default' | 'accent' | 'muted';
  priority: number;
}

/** The labels of a focus: its parts, and at chip level its processes and the ghosts. */
function focusLabels(props: SystemStageProps, focus: FocusId, registry: Map<string, Object3D>): LabelEntry[] {
  const spec = FOCUS[focus];
  const device = spec.device ?? (focus === 'robot' ? 'robot-compute' : null);
  if (!device) return [];
  const hw = props.hardware[device];
  const depth = focusDepth(focus);
  const parts: Part[] =
    depth === 1
      ? hw.parts.filter((p) => p.kind !== 'housing').flatMap((p) => (p.kind === 'board' ? [p] : [p, ...(p.children ?? [])]))
      : depth === 2
        ? (hw.parts.find((p) => p.id === spec.part)?.children ?? [])
        : [];
  // One label per kind of part (four identical IR LEDs get one).
  const seen = new Set<string>();
  const out: LabelEntry[] = [];
  const at = (key: string): RefObject<Object3D> | null => {
    const obj = registry.get(key);
    return obj ? { current: obj } : null;
  };
  for (const p of parts) {
    const kind = p.kind === 'irLed' ? p.label : p.id;
    if (seen.has(kind)) continue;
    seen.add(kind);
    const follow = at(`part:${device}:${p.id}`);
    if (follow)
      out.push({ key: p.id, follow, title: partName(p), caption: p.label, tone: 'default', priority: p.kind === 'soc' || p.kind === 'board' ? 6 : 3 });
  }
  const computer = COMPUTE_OF[device];
  if (depth === 3 && computer) {
    for (const u of props.model.unhosted.filter((x) => x.computer === computer)) {
      const follow = at(plannedKey(computer, u.name));
      if (follow) out.push({ key: `planned:${u.name}`, follow, title: u.name, caption: STATE_TEXT[u.state], tone: 'muted', priority: 1 });
    }
    for (const p of props.model.processes.filter((x) => x.computer === computer)) {
      const follow = at(processKey(p.computer, p.id));
      if (!follow) continue;
      const onQnx = p.state === 'qnx';
      out.push({
        key: p.id,
        follow,
        offset: [0, 0, 0.0035],
        title: p.name,
        caption: STATE_TEXT[p.state],
        tone: onQnx ? 'accent' : 'muted',
        priority: onQnx ? 6 : 2,
      });
    }
  }
  return out;
}

/** The focused level's labels, once its parts have registered their anchors. */
function PartLabels({ props, focus, registry }: { props: SystemStageProps; focus: FocusId; registry: Map<string, Object3D> }) {
  const [labels, setLabels] = useState<LabelEntry[]>([]);
  useEffect(() => {
    // Anchors register on mount; collect them on the next tick.
    const id = window.setTimeout(() => setLabels(focusLabels(props, focus, registry)), 50);
    return () => window.clearTimeout(id);
  }, [props, focus, registry]);
  return (
    <>
      {labels.map((l) => (
        <StageLabel key={l.key} follow={l.follow} offset={l.offset} title={l.title} caption={l.caption} tone={l.tone} priority={l.priority} />
      ))}
    </>
  );
}

/**
 * A part's name on its label: its label up to the colon, in full (the pill wraps a long one,
 * LabelLayer.module.css); the caption gives the rest. It was cut to 26 characters and "…" (#263).
 */
function partName(p: Part): string {
  return p.label.split(':')[0] ?? p.label;
}

function SystemContent(props: SystemStageProps) {
  const focus = useSystemView((s) => s.focus);
  const materials = useSystemMaterials();
  const registry = useMemo(() => new Map<string, Object3D>(), []);
  const register = useCallback(
    (key: string, obj: Object3D | null) => {
      if (obj) registry.set(key, obj);
      else registry.delete(key);
    },
    [registry],
  );
  const robotRef = useRef<Group>(null);
  const pendantRef = useRef<Group>(null);
  const maxMemoryK = useMemo(
    () => Math.max(1, ...props.model.processes.map((p) => p.memoryK ?? 0)),
    [props.model.processes],
  );
  const deviceProps = { model: props.model, materials, scenes: props.scenes, focus, register, maxMemoryK };
  const ceilingY = props.world.layout.ceilingHeightM;
  const azimuth = useMemo(() => preferredAzimuth(props.world.layout), [props.world.layout]);
  return (
    <>
      <group rotation={FLOOR_ROTATION}>
        <Static install={props.installs['room-node']}>
          <Device device={props.hardware['room-node']} {...deviceProps} />
        </Static>
        <Static install={props.installs['ceiling-radar']}>
          <Device device={props.hardware['ceiling-radar']} {...deviceProps} />
        </Static>
        <RobotBay props={props} deviceProps={deviceProps} groupRef={robotRef} azimuth={azimuth} />
        <Follow
          groupRef={pendantRef}
          install={(f) => {
            const r = f?.people.find((p) => p.role === 'Resident');
            return r ? pendantInstall(r) : null;
          }}
        >
          <Device device={props.hardware.pendant} {...deviceProps} />
        </Follow>
      </group>
      <FlowLayer
        flows={props.model.flows}
        calls={props.calls}
        registry={registry}
        ceilingY={ceilingY}
        materials={materials}
        moving={(key) => key.startsWith('part:robot-compute') || key.startsWith('process:robot') || key.startsWith('part:pendant')}
      />
      <Labels props={props} focus={focus} robotRef={robotRef} pendantRef={pendantRef} registry={registry} />
    </>
  );
}

/** Opens the robot (dome, neck and head lift off) while it or a part of it is looked at. */
function useRobotExplode(): () => number {
  const focus = useSystemView((s) => s.focus);
  const value = useRef(0);
  const target = within(focus, 'robot') ? 1 : 0;
  const last = useRef<number | null>(null);
  return useCallback(() => {
    const now = performance.now();
    const dt = last.current === null ? 0 : Math.min(0.1, (now - last.current) / 1000);
    last.current = now;
    value.current = damp(value.current, target, 3, dt);
    return value.current;
  }, [target]);
}

export function SystemStage(props: SystemStageProps) {
  const explode = useRobotExplode();
  return (
    <ApartmentScene
      label="The Vigil system in the apartment: the room node, ceiling radar, robot and pendant, the QNX processes on their chips, and the recorded calls on their cables, traces and radio links"
      layers={LAYERS}
      rig={<SystemRig {...props} />}
      robot={{ explode }}
    >
      <LabelLayer>
        <SystemContent {...props} />
      </LabelLayer>
    </ApartmentScene>
  );
}
