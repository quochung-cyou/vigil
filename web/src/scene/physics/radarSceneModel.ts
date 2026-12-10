/**
 * Everything the radar scene needs, derived once from the static world and
 * the frames: which radar, which bed, where the resident lies, where the
 * beam lands, and where to float the breathing trace.
 */
import type { Furniture, Room, SensorSpec, WorldFrame } from '@/data/contract';
import type { StaticWorld } from '@/data/feeds/Feed';
import { isRobotSensor } from '@/data/store/selectors';
import { pointInPolygon } from '@/lib/geometry2d';
import type { Vec2, Vec3 } from '@/lib/vec';
import { beamHit, inBedPose, type BedPose } from './radarGeometry';

export interface RadarSceneModel {
  sensor: SensorSpec;
  bed: Furniture | null;
  room: Room | null;
  pose: BedPose | null;
  /** +1: head at the bed's local +x end. */
  headSign: 1 | -1;
  target: Vec3;
  beamLength: number;
  trace: { from: Vec2; to: Vec2; heightM: number };
}

/** Height above the mattress where the beam meets the chest surface. */
const CHEST_RISE_M = 0.18;

export function radarSceneModel(
  world: StaticWorld,
  frames: readonly WorldFrame[],
  residentId: string,
  cameraSide: Vec2,
): RadarSceneModel | null {
  const sensor = world.sensors.find((s) => s.kind === 'Radar60GHz' && !isRobotSensor(s));
  if (!sensor) return null;
  const mount: Vec2 = [sensor.mount[0], sensor.mount[1]];
  const beds = world.layout.furniture.filter((f) => f.kind === 'Bed');
  const bed =
    beds.sort(
      (a, b) =>
        Math.hypot(a.position[0] - mount[0], a.position[1] - mount[1]) -
        Math.hypot(b.position[0] - mount[0], b.position[1] - mount[1]),
    )[0] ?? null;
  const pose = inBedPose(frames, residentId);
  const surface = (pose?.supportHeightM ?? bed?.sizeM[2] ?? 0.55) + CHEST_RISE_M;
  const hit = beamHit(sensor.mount, sensor.axis, surface, sensor.rangeM);
  const yaw = pose?.yawRad ?? bed?.yawRad ?? 0;
  const head: Vec2 = [Math.cos(yaw), Math.sin(yaw)];
  const bedX: Vec2 = bed ? [Math.cos(bed.yawRad), Math.sin(bed.yawRad)] : [1, 0];
  const headSign = head[0] * bedX[0] + head[1] * bedX[1] >= 0 ? 1 : -1;
  let lateral: Vec2 = [head[1], -head[0]];
  if (lateral[0] * cameraSide[0] + lateral[1] * cameraSide[1] > 0)
    lateral = [-lateral[0], -lateral[1]];
  const centre: Vec2 = pose?.position ?? bed?.position ?? mount;
  const mid: Vec2 = [centre[0] + lateral[0] * 0.85, centre[1] + lateral[1] * 0.85];
  const room =
    (bed && world.layout.rooms.find((r) => pointInPolygon(bed.position, r.polygon))) ?? null;
  return {
    sensor,
    bed,
    room,
    pose,
    headSign,
    target: hit.point,
    beamLength: hit.distance,
    trace: {
      from: [mid[0] - head[0] * 0.65, mid[1] - head[1] * 0.65],
      to: [mid[0] + head[0] * 0.65, mid[1] + head[1] * 0.65],
      heightM: 1.45,
    },
  };
}
