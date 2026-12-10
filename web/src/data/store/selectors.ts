/** Pure lookups over feed data, shared by the scene and the dashboard. */
import type {
  CareEvent,
  DeviceSpec,
  Furniture,
  FurnitureKind,
  Layout,
  PersonFrame,
  ResidentInfo,
  SensorSpec,
  WorldFrame,
} from '@/data/contract';
import { deviceRole } from '@/data/devices/deviceIds';
import type { StaticWorld } from '@/data/feeds/Feed';
import { countAtOrBefore, indexAtOrBefore, type Timed } from '@/data/timeline/frameIndex';

export function findPerson(frame: WorldFrame | null, id: string | null): PersonFrame | null {
  if (!frame || id === null) return null;
  return frame.people.find((p) => p.id === id) ?? null;
}

export function residentInfo(world: StaticWorld | null, id: string | null): ResidentInfo | null {
  if (!world || id === null) return null;
  return world.residents.find((r) => r.id === id) ?? null;
}

/** The explicitly selected resident, or the first one the feed knows. */
export function focusResidentId(world: StaticWorld | null, selected: string | null): string | null {
  if (!world) return null;
  if (selected !== null && world.residents.some((r) => r.id === selected)) return selected;
  return world.residents[0]?.id ?? null;
}

/** The newest item at or before time t. */
export function latestAt<T extends Timed>(items: readonly T[], t: number): T | null {
  return items[indexAtOrBefore(items, t)] ?? null;
}

/** Items at or before t (the night so far). */
export function upTo<T extends Timed>(items: readonly T[], t: number): readonly T[] {
  const n = countAtOrBefore(items, t);
  return n === items.length ? items : items.slice(0, n);
}

export function eventsForResident(events: readonly CareEvent[], residentId: string): CareEvent[] {
  return events.filter((e) => e.residentId === residentId);
}

export function furnitureOfKind(layout: Layout, kind: FurnitureKind): Furniture[] {
  return layout.furniture.filter((f) => f.kind === kind);
}

export function sensorsOfDevice(sensors: readonly SensorSpec[], deviceId: string): SensorSpec[] {
  return sensors.filter((s) => s.device === deviceId);
}

/** Robot-mounted sensors use robot-relative mounts; everything else is fixed in the room. */
export function isRobotSensor(sensor: SensorSpec): boolean {
  return deviceRole(sensor.device) === 'robot';
}

export function deviceById(world: StaticWorld | null, id: string | null): DeviceSpec | null {
  if (!world || id === null) return null;
  return world.devices.find((d) => d.id === id) ?? null;
}
