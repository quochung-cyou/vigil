import { useMemo } from 'react';
import type { Object3D } from 'three';
import type {
  DeviceAssembly,
  LightMode,
  RobotGeometry,
  RobotSpec,
  SensorSpec,
} from '@/data/contract';
import type { CadDevice } from '@/data/hardware/cad';
import type { Vec3 } from '@/lib/vec';
import { StageCameraRig } from '@/scene/camera/StageCameraRig';
import { AssemblyLayer, type AssemblyShow } from '@/scene/hardware/AssemblyLayer';
import { cadMaterials, CUTAWAY_MATERIALS } from '@/scene/hardware/cadScene';
import { ShellCutaway } from '@/scene/hardware/ShellCutaway';
import { LabelLayer } from '@/scene/labels/LabelLayer';
import { useMaterials } from '@/scene/materials/materialsContext';
import { explodeOffsets } from '@/scene/robot/explode';
import { robotDimensions } from '@/scene/robot/robotDimensions';
import { SceneCanvas } from '@/scene/SceneCanvas';
import { FramesReady } from '@/scene/system/FramesReady';
import { Studio } from './Studio';
import { StudioRobot } from './StudioRobot';
import { useDampedValue } from './useDampedValue';

export interface InsideScene {
  device: DeviceAssembly;
  /** The device's CAD (GLB scene) and its manifest entry. */
  scene: Object3D;
  cad: CadDevice;
  view: AssemblyShow & { cutaway: boolean };
  highlight: string | null;
  clashParts: ReadonlySet<string>;
  onHover: (partId: string | null) => void;
  highlightCable: string | null;
  onHoverCable: (cableId: string | null) => void;
}

export interface HardwareSceneProps {
  spec: RobotSpec;
  geometry: RobotGeometry;
  sensors: readonly SensorSpec[];
  exploded: boolean;
  light: LightMode;
  neckM: number;
  shutterOpen: boolean;
  onReady: () => void;
  /** The CAD, harness, flows and fields, once loaded. */
  inside?: InsideScene | null;
}

/** Heights the small devices are shown at [D]: the room node at ceiling-mount scale, the pendant on its stand. */
const DEVICE_LIFT_M: Record<string, number> = {
  robot: 0,
  'room-node': 1.1,
  'ceiling-radar': 1.1,
  pendant: 0.25,
};

/** The CAD drawn with the same damped explode and neck as the robot model. */
function Inside({
  geometry,
  exploded,
  neckM,
  light,
  inside,
}: {
  geometry: RobotGeometry;
  exploded: boolean;
  neckM: number;
  light: LightMode;
  inside: InsideScene;
}) {
  const dims = useMemo(() => robotDimensions(geometry), [geometry]);
  const explode = useDampedValue(exploded ? 1 : 0, 2.6, 0);
  const neck = useDampedValue(neckM, 3);
  const robot = inside.device.id === 'robot';
  const m = useMaterials();
  // One cut for both drawings of the shell: the robot model's and the CAD's.
  const cut = useMemo(
    () => [m.robotShell, m.robotBumper, ...cadMaterials(inside.scene, CUTAWAY_MATERIALS)],
    [m, inside.scene],
  );
  return (
    <>
      <AssemblyLayer
        device={inside.device}
        scene={inside.scene}
        cad={inside.cad}
        neck={() => (robot ? neck.current : inside.device.neckM)}
        explode={() => (robot ? explode.current : 0)}
        headLift={() => explodeOffsets(dims, explode.current).head}
        show={inside.view}
        highlight={inside.highlight}
        clashParts={inside.clashParts}
        onHover={inside.onHover}
        highlightCable={inside.highlightCable}
        onHoverCable={inside.onHoverCable}
        light={light}
        labels={exploded && inside.view.parts}
        liftM={DEVICE_LIFT_M[inside.device.id] ?? 0}
      />
      <ShellCutaway on={() => robot && inside.view.cutaway} materials={cut} />
    </>
  );
}

/** What the camera frames: the device's extent at its height (the exploded robot is taller). */
function framePoints(
  geometry: RobotGeometry,
  exploded: boolean,
  inside: InsideScene | null | undefined,
): [Vec3, Vec3] {
  const id = inside?.device.id ?? 'robot';
  if (id === 'robot') {
    const r = geometry.baseRadiusM;
    const lift = exploded ? explodeOffsets(robotDimensions(geometry), 1).head : 0;
    const top = geometry.overallHeightM[1] + lift;
    return [
      [-r, -r, 0],
      [r, r, top],
    ];
  }
  const z = DEVICE_LIFT_M[id] ?? 0;
  const half = Math.max(...(inside?.device.parts.map((p) => Math.max(...p.sizeM)) ?? [0.1])) * 0.9;
  return [
    [-half, -half, z - half],
    [half, half, z + half],
  ];
}

/** The robot (or a device) on a turning stage; parts fly apart in the exploded view. */
export function HardwareScene({ onReady, inside, ...robot }: HardwareSceneProps) {
  const g = robot.geometry;
  const frame = useMemo(() => framePoints(g, robot.exploded, inside), [g, robot.exploded, inside]);
  const [lo, hi] = frame;
  const centre: Vec3 = [(lo[0] + hi[0]) / 2, (lo[1] + hi[1]) / 2, (lo[2] + hi[2]) / 2];
  const subject = Math.max(hi[0] - lo[0], hi[2] - lo[2]) / 2;
  const deviceId = inside?.device.id ?? 'robot';
  // The CAD draws the whole robot while its parts are shown; otherwise the robot model does.
  const cadRobot = deviceId === 'robot' && (inside?.view.parts ?? false);
  return (
    <SceneCanvas
      label={`${robot.spec.name} on a turning stage, ${robot.exploded ? 'exploded view' : 'assembled'}`}
      fx={{ aoRadius: 0.18, bloom: 0.85 }}
    >
      <StageCameraRig frame={frame} scale="object" autoOrbit />
      <LabelLayer>
        <Studio radius={g.baseRadiusM * 2 * 1.35} target={centre} subjectRadius={subject} />
        <group visible={deviceId === 'robot' && !cadRobot}>
          <StudioRobot {...robot} markers={!cadRobot} />
        </group>
        {inside ? (
          <Inside
            geometry={g}
            exploded={robot.exploded}
            neckM={robot.neckM}
            light={robot.light}
            inside={inside}
          />
        ) : null}
      </LabelLayer>
      <FramesReady onReady={onReady} />
    </SceneCanvas>
  );
}
