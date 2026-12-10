/**
 * The measured clouds of the recording being played: loads them once per
 * recording (cloudStore checks every link back to that recording) and
 * returns the ones that are ready.
 */
import { useEffect, useMemo } from 'react';
import type { SensorSpec } from '@/data/contract';
import { useFeedStore } from '@/data/store/feedStore';
import { useViewStore } from '@/data/store/viewStore';
import { useCloudStore, type SensorCloud } from './cloudStore';

export interface ReadyCloud {
  sensor: SensorSpec;
  cloud: SensorCloud;
}

export function useSensorClouds(): readonly ReadyCloud[] {
  const world = useFeedStore((s) => s.world);
  const kind = useFeedStore((s) => s.kind);
  const recordingId = world?.meta.id ?? null;
  const load = useCloudStore((s) => s.load);
  const loadedFor = useCloudStore((s) => s.recordingId);
  const clouds = useCloudStore((s) => s.clouds);
  useEffect(() => {
    if (!world || !recordingId) return;
    // Replays are checked against the site's manifest entry of this recording.
    load(recordingId, world.sensors, kind === 'replay');
  }, [world, recordingId, kind, load]);
  return useMemo(() => {
    if (!world || loadedFor !== recordingId) return [];
    const out: ReadyCloud[] = [];
    for (const sensor of world.sensors) {
      const cloud = clouds[sensor.id];
      if (cloud?.status === 'ready') out.push({ sensor, cloud });
    }
    return out;
  }, [world, loadedFor, recordingId, clouds]);
}

/** The ceiling camera's measured cloud, if this recording has one. */
export function useCeilingCloud(): ReadyCloud | null {
  const ready = useSensorClouds();
  return ready.find((c) => c.sensor.kind === 'CeilingCamera') ?? null;
}

/** True in the sensor view when there is a ceiling cloud to show instead of the simulation. */
export function useMeasuredOnly(): boolean {
  const sensorPreset = useViewStore((s) => s.preset === 'sensor');
  const ceiling = useCeilingCloud();
  return sensorPreset && ceiling !== null;
}
