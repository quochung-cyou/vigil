/**
 * The rigged humans' manifest: characters, the file per level of detail, the
 * clips every file carries and the measured gait of each walk clip. The JSON
 * is assets/humans/manifest.json, copied here by tools/humans/sync_web.py
 * (byte-identical, `--check` verifies); the .glb files are served from
 * public/humans/ by the same tool.
 */
import raw from './manifest.json';
import rawLift from './breath_lift.json';

/** Every character (tools/humans/characters.py; vigil-body `CharacterId::ALL`). */
export const CHARACTER_IDS = [
  'resident_female',
  'resident_male',
  'caregiver',
  'resident_female_2',
  'resident_male_2',
  'resident_female_3',
  'caregiver_male',
  'caregiver_2',
] as const;
/**
 * Who a resident (or visitor) and a staff member can be drawn as, in the order
 * vigil-body `rig::RESIDENTS` and `rig::STAFF` pick from by id hash: the order
 * decides who looks like whom, in the camera image and on the website alike.
 */
export const RESIDENT_CHARACTERS = [
  'resident_female',
  'resident_male',
  'resident_female_2',
  'resident_male_2',
  'resident_female_3',
] as const;
export const STAFF_CHARACTERS = ['caregiver', 'caregiver_male', 'caregiver_2'] as const;
export type CharacterId = (typeof CHARACTER_IDS)[number];
export const LODS = ['lod0', 'lod1', 'lod2'] as const;
export type Lod = (typeof LODS)[number];

/** A walk clip's measured stride: speedMps = strideM / cycleS. */
export interface Gait {
  strideM: number;
  cycleS: number;
  speedMps: number;
}

export interface CharacterInfo {
  id: CharacterId;
  label: string;
  heightM: number;
  file: Record<Lod, string>;
  /** Size of each file, bytes (the manifest's; the stage loader's total under a compressed transfer). */
  bytes: Record<Lod, number>;
  clips: readonly string[];
  gait: Readonly<Record<string, Gait>>;
  /**
   * Per clip, metres the figure rises per metre of [rib cage, abdomen]
   * excursion so the skin on the support is not pushed into it
   * (breath_lift.json, vigil-body breath::support_lift).
   */
  breathLift: Readonly<Record<string, readonly [number, number]>>;
}

function fail(msg: string): never {
  throw new Error(`humans manifest: ${msg}`);
}

function num(v: unknown, what: string): number {
  if (typeof v !== 'number' || !Number.isFinite(v)) fail(`${what} is not a number`);
  return v;
}

function obj(v: unknown, what: string): Record<string, unknown> {
  if (v === null || typeof v !== 'object' || Array.isArray(v)) fail(`${what} is not an object`);
  return v as Record<string, unknown>;
}

/** Validate the manifest and the lift file; throws with the first problem found. */
export function parseHumansManifest(data: unknown, liftData: unknown): Record<CharacterId, CharacterInfo> {
  const chars = obj(obj(data, 'manifest').characters, 'characters');
  const lifts = obj(obj(liftData, 'breath_lift').characters, 'breath_lift.characters');
  const out = {} as Record<CharacterId, CharacterInfo>;
  for (const id of CHARACTER_IDS) {
    const c = obj(chars[id], id);
    const files = obj(c.files, `${id}.files`);
    const file = (lod: Lod): string => {
      const name = obj(files[lod], `${id}.files.${lod}`).file;
      if (typeof name !== 'string' || !name.endsWith('.glb')) fail(`${id}.files.${lod}.file`);
      return name;
    };
    const bytes = (lod: Lod): number =>
      num(obj(files[lod], `${id}.files.${lod}`).bytes, `${id}.files.${lod}.bytes`);
    const clips = c.clips;
    if (!Array.isArray(clips) || !clips.every((x) => typeof x === 'string')) fail(`${id}.clips`);
    const gaitRaw = obj(c.gait, `${id}.gait`);
    const gait: Record<string, Gait> = {};
    for (const [clip, g] of Object.entries(gaitRaw)) {
      const o = obj(g, `${id}.gait.${clip}`);
      gait[clip] = {
        strideM: num(o.strideM, `${id}.gait.${clip}.strideM`),
        cycleS: num(o.cycleS, `${id}.gait.${clip}.cycleS`),
        speedMps: num(o.speedMps, `${id}.gait.${clip}.speedMps`),
      };
    }
    const liftRaw = obj(lifts[id], `breath_lift.${id}`);
    const breathLift: Record<string, readonly [number, number]> = {};
    for (const clip of clips) {
      const v = liftRaw[clip];
      if (!Array.isArray(v) || v.length !== 2) fail(`breath_lift.${id}.${clip}`);
      breathLift[clip] = [num(v[0], `breath_lift.${id}.${clip}[0]`), num(v[1], `breath_lift.${id}.${clip}[1]`)];
    }
    out[id] = {
      id,
      label: typeof c.label === 'string' ? c.label : id,
      heightM: num(c.heightM, `${id}.heightM`),
      file: { lod0: file('lod0'), lod1: file('lod1'), lod2: file('lod2') },
      bytes: { lod0: bytes('lod0'), lod1: bytes('lod1'), lod2: bytes('lod2') },
      clips,
      gait,
      breathLift,
    };
  }
  return out;
}

export const HUMANS: Record<CharacterId, CharacterInfo> = parseHumansManifest(raw, rawLift);

/**
 * How far a figure rises above its support for its breathing, m: the
 * layers' clips weighted, linear in the excursions (vigil-body pose::evaluate
 * does the same, so the camera, the radar and this page move one surface).
 */
export function supportLift(
  character: CharacterId,
  layers: readonly { clip: string; weight: number }[],
  chestM: number,
  abdomenM: number,
): number {
  const lift = HUMANS[character].breathLift;
  let up = 0;
  for (const l of layers) {
    const f = lift[l.clip];
    if (!f) throw new Error(`humans manifest: no breath lift for ${character} ${l.clip}`);
    up += l.weight * (f[0] * chestM + f[1] * abdomenM);
  }
  return up;
}
