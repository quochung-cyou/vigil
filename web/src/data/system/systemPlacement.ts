/**
 * Where the devices are installed in the apartment and where any point on
 * them is, in the world frame (contract: x east, y north, z up, metres):
 *  - the room node in the bedroom corner, at the ceiling camera's mount
 *    (the recording's sensor spec) against the ceiling (the layout's height);
 *  - the ceiling radar at its commissioned mount above the bed;
 *  - the E-Call receiver inside the room node (vigil-hw's room node layout);
 *  - the robot's compute bay in its body, at the robot's pose each frame;
 *  - the pendant on the resident, at a wearing height per posture [D].
 * Matrices are built in the world frame; the scene draws everything inside
 * one group that maps the world frame onto three.js's (coords.ts).
 */
import { Euler, Matrix4, Vector3 } from 'three';
import type { Layout, PersonFrame, Posture, SensorSpec } from '@/data/contract';
import { isRobotSensor } from '@/data/store/selectors';
import type { Vec3 } from '@/lib/vec';
import type { DeviceHardware, HardwareId, Part } from './systemHardware';

export interface Install {
  /** World position of the device frame's origin. */
  position: Vec3;
  /** Rotation about the world z axis, radians. */
  yaw: number;
  /** Then about the device's x axis (a board standing on a wall), radians. */
  pitch: number;
}

export interface StaticInstalls {
  'room-node': Install;
  'ceiling-radar': Install;
}

export interface InstallInputs {
  layout: Layout;
  sensors: readonly SensorSpec[];
}

function sensor(sensors: readonly SensorSpec[], kind: SensorSpec['kind']): SensorSpec {
  const s = sensors.find((x) => x.kind === kind && !isRobotSensor(x));
  if (!s) throw new Error(`The recording has no room-mounted ${kind}`);
  return s;
}

/** The ceiling camera of the recording: its mount is the room node's corner. */
export function ceilingCamera(sensors: readonly SensorSpec[]): SensorSpec {
  return sensor(sensors, 'CeilingCamera');
}

export function ceilingRadarSensor(sensors: readonly SensorSpec[]): SensorSpec {
  return sensor(sensors, 'Radar60GHz');
}

/**
 * The room node and the ceiling radar on the ceiling above their mounts, in world axes: the
 * frame vigil-hw draws both devices in ("on the ceiling above the mount, world axes").
 */
export function staticInstalls(inp: InstallInputs): StaticInstalls {
  const ceiling = inp.layout.ceilingHeightM;
  const cam = ceilingCamera(inp.sensors);
  const radar = ceilingRadarSensor(inp.sensors);
  return {
    'room-node': { position: [cam.mount[0], cam.mount[1], ceiling], yaw: 0, pitch: 0 },
    'ceiling-radar': { position: [radar.mount[0], radar.mount[1], ceiling], yaw: 0, pitch: 0 },
  };
}

/** Wearing height of the pendant above the person's support, per posture [D]. */
export const PENDANT_HEIGHT_M: Record<Posture, number> = {
  Standing: 1.25,
  Walking: 1.25,
  Sitting: 0.75,
  Lying: 0.18,
  OnFloor: 0.15,
};

export function pendantInstall(person: Pick<PersonFrame, 'position' | 'yawRad' | 'posture' | 'supportHeightM'>): Install {
  const lying = person.posture === 'Lying' || person.posture === 'OnFloor';
  return {
    position: [person.position[0], person.position[1], person.supportHeightM + PENDANT_HEIGHT_M[person.posture]],
    yaw: person.yawRad,
    // Upright on the chest; flat when lying [D].
    pitch: lying ? 0 : Math.PI / 2,
  };
}

export function robotInstall(position: [number, number], yawRad: number): Install {
  return { position: [position[0], position[1], 0], yaw: yawRad, pitch: 0 };
}

/**
 * Exploded view of the robot's electronics bay [D]: when the robot is opened
 * the bay slides out of the shell toward the camera and up, so its boards are
 * not behind the shell wall. `k` 0 (in place) … 1 (out); `azimuth` is the
 * camera's (cameraMath convention: the camera sits along azimuthVector).
 */
export const BAY_OUT_M = 0.42;
export const BAY_UP_M = 0.32;

export function bayOffset(azimuth: number, k: number): Vec3 {
  return [Math.cos(azimuth) * BAY_OUT_M * k, Math.sin(azimuth) * BAY_OUT_M * k, BAY_UP_M * k];
}

export function liftedOut(i: Install, azimuth: number, k: number): Install {
  const o = bayOffset(azimuth, k);
  return { ...i, position: [i.position[0] + o[0], i.position[1] + o[1], i.position[2] + o[2]] };
}

export function installMatrix(i: Install, out = new Matrix4()): Matrix4 {
  const m = out.makeRotationZ(i.yaw);
  if (i.pitch) m.multiply(new Matrix4().makeRotationX(i.pitch));
  m.setPosition(i.position[0], i.position[1], i.position[2]);
  return m;
}

/** A part's frame in its parent's: at its bottom-face centre, turned by its rpy (R = Rz·Ry·Rx). */
export function partLocalMatrix(p: Pick<Part, 'at' | 'rpy'>, out = new Matrix4()): Matrix4 {
  out.makeRotationFromEuler(new Euler(p.rpy[0], p.rpy[1], p.rpy[2], 'ZYX'));
  out.setPosition(p.at[0], p.at[1], p.at[2]);
  return out;
}

/** Device-frame matrix of the last part of a chain (each child sits on its parent board's top face). */
export function chainMatrix(chain: readonly Part[], out = new Matrix4()): Matrix4 {
  out.identity();
  const local = new Matrix4();
  chain.forEach((p, i) => {
    if (i > 0) {
      const parent = chain[i - 1] as Part;
      out.multiply(new Matrix4().makeTranslation(0, 0, parent.size[2]));
    }
    out.multiply(partLocalMatrix(p, local));
  });
  return out;
}

/** Device-frame point at the top centre of a part (where a trace or cable meets it). */
export function partTop(chain: readonly Part[], out = new Vector3()): Vector3 {
  const last = chain[chain.length - 1];
  return out.set(0, 0, last ? last.size[2] : 0).applyMatrix4(chainMatrix(chain));
}

/** The device-frame chain to a part, or throws: a path naming a missing part is a programming error. */
export function chainTo(device: DeviceHardware, part: string): Part[] {
  const walk = (parts: readonly Part[], acc: Part[]): Part[] | null => {
    for (const p of parts) {
      if (p.id === part) return [...acc, p];
      const hit = p.children ? walk(p.children, [...acc, p]) : null;
      if (hit) return hit;
    }
    return null;
  };
  const chain = walk(device.parts, []);
  if (!chain) throw new Error(`${device.id} has no part ${part}`);
  return chain;
}

export type DynamicInstalls = Record<HardwareId, Install | null>;
