/**
 * Loading what the depth sensors measured for the recording being played.
 *
 * For every sensor of the world that measures 3D (the ceiling camera's
 * depth head, the robot's D435), the writers put
 * `recordings/<recording id>_cloud_<sensor id>.json` (a `vigil-pointcloud/1`
 * manifest) beside the recording, and its payload next to it. A missing
 * file is a normal state ("absent": that sensor's cloud was not recorded).
 *
 * A cloud is shown only when it provably belongs to what is on screen:
 * - the manifest names this recording and this sensor;
 * - the payload's sha256 is the manifest's;
 * - for replays, the manifest's `recordingSha256` is the run's full JSON
 *   behind the site's copy of the recording (`recordings/manifest.json`,
 *   data/feeds/siteFiles), so a cloud made from another run is refused,
 *   never shown over this one;
 * - frames and class bytes are consistent with the payload.
 * Anything else is an error with the reason, not a silent fallback.
 */
import { create } from 'zustand';
import type { SensorSpec } from '@/data/contract';
import { assetUrl } from '@/data/config';
import { sha256Hex } from '@/data/feeds/sha256';
import { requireMadeFrom } from '@/data/feeds/siteFiles';
import {
  angularPitchRad,
  meanFramePoints,
  parsePointCloudManifest,
  pointCloudProblems,
  type PointCloudManifest,
} from './cloudFormat';

/** Sensor kinds whose measurements are 3D points. */
export const CLOUD_SENSOR_KINDS: readonly SensorSpec['kind'][] = ['CeilingCamera', 'DepthCamera'];

export type CloudStatus = 'loading' | 'ready' | 'absent' | 'error';

export interface SensorCloud {
  sensorId: string;
  status: CloudStatus;
  manifest: PointCloudManifest | null;
  /** The payload as int16 (four per point: x, y, z, class|intensity). */
  records: Int16Array | null;
  /** Angular spacing of the sensor's points (field of view over points per frame), rad. */
  pitchRad: number;
  /** Extent of every measured point, world frame (min x, min y, max x, max y), m. */
  bounds: readonly [number, number, number, number] | null;
  error: string | null;
}

/** Floor-plan extent of all records (world x, y), m; null for an empty payload. */
export function recordBounds(
  m: Pick<PointCloudManifest, 'origin' | 'unitM'>,
  records: Int16Array,
): [number, number, number, number] | null {
  if (records.length < 4) return null;
  let minX = Infinity;
  let minY = Infinity;
  let maxX = -Infinity;
  let maxY = -Infinity;
  for (let i = 0; i + 3 < records.length; i += 4) {
    const x = records[i] ?? 0;
    const y = records[i + 1] ?? 0;
    if (x < minX) minX = x;
    if (x > maxX) maxX = x;
    if (y < minY) minY = y;
    if (y > maxY) maxY = y;
  }
  const [ox, oy] = m.origin;
  return [ox + minX * m.unitM, oy + minY * m.unitM, ox + maxX * m.unitM, oy + maxY * m.unitM];
}

export function cloudManifestUrl(recordingId: string, sensorId: string): string {
  return assetUrl(`recordings/${recordingId}_cloud_${sensorId}.json`);
}

function payloadUrl(payload: string): string {
  if (payload.includes('/') || payload.includes('..'))
    throw new Error(`payload "${payload}" must be a file name`);
  return assetUrl(`recordings/${payload}`);
}

/** A 404 or the SPA's HTML page instead of JSON: the file is not there. */
function missing(response: Response): boolean {
  return (
    response.status === 404 || (response.headers.get('content-type') ?? '').includes('text/html')
  );
}

/** Load and check one sensor's cloud. */
export async function loadSensorCloud(
  recordingId: string,
  sensor: Pick<SensorSpec, 'id' | 'fovDeg'>,
  replay: boolean,
): Promise<SensorCloud> {
  const base = {
    sensorId: sensor.id,
    manifest: null,
    records: null,
    pitchRad: 0,
    bounds: null,
    error: null,
  };
  try {
    const res = await fetch(cloudManifestUrl(recordingId, sensor.id));
    if (missing(res)) return { ...base, status: 'absent' };
    if (!res.ok) throw new Error(`manifest HTTP ${res.status}`);
    const manifest = parsePointCloudManifest(await res.json());
    if (manifest.recording !== recordingId)
      throw new Error(`the cloud is for recording "${manifest.recording}", not "${recordingId}"`);
    if (manifest.sensorId !== sensor.id)
      throw new Error(`the cloud is from sensor "${manifest.sensorId}", not "${sensor.id}"`);
    const pay = await fetch(payloadUrl(manifest.payload));
    if (!pay.ok || missing(pay)) throw new Error(`payload ${manifest.payload}: HTTP ${pay.status}`);
    const payload = await pay.arrayBuffer();
    const sha = await sha256Hex(payload);
    if (sha !== manifest.payloadSha256)
      throw new Error(`payload sha256 ${sha.slice(0, 12)}… is not the manifest's`);
    const problems = pointCloudProblems(manifest, payload);
    if (problems.length) throw new Error(problems[0]);
    if (replay) await requireMadeFrom(recordingId, manifest.recordingSha256, 'the cloud');
    const records = new Int16Array(payload);
    return {
      ...base,
      status: 'ready',
      manifest,
      records,
      pitchRad: angularPitchRad(sensor.fovDeg, meanFramePoints(manifest)),
      bounds: recordBounds(manifest, records),
    };
  } catch (error) {
    return {
      ...base,
      status: 'error',
      error: error instanceof Error ? error.message : String(error),
    };
  }
}

interface CloudsState {
  /** The recording the clouds were loaded for. */
  recordingId: string | null;
  clouds: Readonly<Record<string, SensorCloud>>;
  /**
   * Load every 3D sensor's cloud for a recording (once per recording);
   * `replay`: check each against the site's recording (a live feed has no file).
   */
  load: (recordingId: string, sensors: readonly SensorSpec[], replay: boolean) => void;
}

export const useCloudStore = create<CloudsState>()((set, get) => ({
  recordingId: null,
  clouds: {},
  load: (recordingId, sensors, replay) => {
    if (get().recordingId === recordingId) return;
    const wanted = sensors.filter((s) => CLOUD_SENSOR_KINDS.includes(s.kind));
    const loading: Record<string, SensorCloud> = {};
    for (const s of wanted)
      loading[s.id] = {
        sensorId: s.id,
        status: 'loading',
        manifest: null,
        records: null,
        pitchRad: 0,
        bounds: null,
        error: null,
      };
    set({ recordingId, clouds: loading });
    for (const s of wanted) {
      void loadSensorCloud(recordingId, s, replay).then((cloud) => {
        if (get().recordingId !== recordingId) return;
        set((st) => ({ clouds: { ...st.clouds, [s.id]: cloud } }));
      });
    }
  },
}));

/** The ready cloud of a sensor kind (the ceiling camera's or the robot's), if any. */
export function readyCloudOfKind(
  clouds: Readonly<Record<string, SensorCloud>>,
  sensors: readonly SensorSpec[],
  kind: SensorSpec['kind'],
): SensorCloud | null {
  for (const s of sensors) {
    const c = clouds[s.id];
    if (s.kind === kind && c?.status === 'ready') return c;
  }
  return null;
}
