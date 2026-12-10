/**
 * A robot's mapping run as the cloud serves it (C2, agreed with PLATFORM):
 *
 * - `GET .../maps/{map}/replay`: the vigil-mapreplay/2 manifest exactly as
 *   the robot wrote it; 404 `no_replay` while the robot has not sent it;
 * - `GET .../maps/{map}/replay/{name}`: the bytes of a file the manifest or
 *   the map's SiteMap names (the payload, the TSDF mesh).
 *
 * Every file is checked against its sha256 (the manifest's for the
 * payload, the SiteMap's for the mesh) before it is decoded.
 */
import type { SiteMap } from '@/data/contract';
import { ApiError, type ApiSource } from '@/data/api/source';
import {
  decodeMesh,
  decodeReplay,
  parseReplayManifest,
  sha256Hex,
  type MeshData,
  type ReplayData,
} from '@/scene/mapping/replayFormat';

/** A robot's mapping run, decoded, its payload and mesh checked against their sha256. */
export interface MappingRun {
  data: ReplayData;
  mesh: MeshData | null;
}

/** The run of map version `mapId`, or null while the robot has not sent it. */
export async function loadMappingRun(
  source: ApiSource,
  base: string,
  mapId: string,
  map: SiteMap,
): Promise<MappingRun | null> {
  const at = `${base}/maps/${encodeURIComponent(mapId)}/replay`;
  let manifestJson: unknown;
  try {
    manifestJson = await source.get<unknown>(at);
  } catch (e) {
    if (e instanceof ApiError && e.status === 404) return null;
    throw e;
  }
  const manifest = parseReplayManifest(manifestJson);
  const file = async (name: string, sha256: string, what: string) => {
    const bytes = await source.getBytes(`${at}/${encodeURIComponent(name)}`);
    if ((await sha256Hex(bytes)) !== sha256) throw new Error(`${what} does not match its sha256`);
    return bytes;
  };
  const payload = await file(manifest.payload, manifest.payloadSha256, 'the run');
  const mesh = map.mesh
    ? decodeMesh(await file(map.mesh.file, map.mesh.sha256, 'the surface'))
    : null;
  return { data: decodeReplay(manifest, payload), mesh };
}
