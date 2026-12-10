/**
 * The robot hardware export (public/hardware/robot.json, written by vigil-hw
 * `vigil_robot_files --web-out`): parsed, and checked against its manifest's
 * sha256, so the page never shows a file that is not the one the generator
 * wrote. Pure; the store fetches.
 */
import type { HardwareExport, RobotGeometry, RobotSpec } from '@/data/contract';

export interface HardwareManifest {
  generator: string;
  commit: string;
  inputsCommitted: boolean;
  inputs: Record<string, string>;
  outputs: Record<string, string>;
}

function isRecord(v: unknown): v is Record<string, unknown> {
  return typeof v === 'object' && v !== null && !Array.isArray(v);
}

export function parseManifest(data: unknown): HardwareManifest {
  if (
    !isRecord(data) ||
    !isRecord(data.outputs) ||
    typeof data.outputs['robot.json'] !== 'string'
  ) {
    throw new Error('hardware manifest: missing outputs["robot.json"]');
  }
  return data as unknown as HardwareManifest;
}

const GEOMETRY_NUMBERS: (keyof RobotGeometry)[] = [
  'baseRadiusM',
  'baseHeightM',
  'domeRiseM',
  'wheelRadiusM',
  'wheelWidthM',
  'wheelOffsetM',
  'casterRadiusM',
  'neckMaxM',
  'headRadiusM',
  'headHeightM',
  'bumperRadiusM',
  'bumperZ0M',
  'bumperZ1M',
  'cliffHeightM',
  'cliffTiltDeg',
];

export function parseHardware(data: unknown): HardwareExport {
  if (!isRecord(data) || !isRecord(data.geometry)) throw new Error('hardware export: no geometry');
  const g = data.geometry;
  for (const k of GEOMETRY_NUMBERS) {
    if (typeof g[k] !== 'number' || !Number.isFinite(g[k])) {
      throw new Error(`hardware export: geometry.${k} is not a number`);
    }
  }
  for (const k of ['casters', 'cliffSensors', 'cliffSpots']) {
    if (!Array.isArray(g[k])) throw new Error(`hardware export: geometry.${k} is not a list`);
  }
  for (const k of ['bom', 'checks', 'stability', 'datasheets', 'inventory', 'open', 'devices']) {
    if (!Array.isArray(data[k])) throw new Error(`hardware export: ${k} is not a list`);
  }
  for (const k of ['mass', 'mujoco', 'safety', 'power', 'battery', 'wiring']) {
    if (!isRecord(data[k])) throw new Error(`hardware export: ${k} is missing`);
  }
  return data as unknown as HardwareExport;
}

export async function sha256HexBytes(bytes: BufferSource): Promise<string> {
  const digest = await globalThis.crypto.subtle.digest('SHA-256', bytes);
  return Array.from(new Uint8Array(digest), (b) => b.toString(16).padStart(2, '0')).join('');
}

export async function sha256Hex(text: string): Promise<string> {
  return sha256HexBytes(new TextEncoder().encode(text));
}

/** Parse robot.json and require its sha256 to be the manifest's. */
export async function verifiedHardware(
  robotJson: string,
  manifest: HardwareManifest,
): Promise<HardwareExport> {
  const sha = await sha256Hex(robotJson);
  const expected = manifest.outputs['robot.json'];
  if (sha !== expected) {
    throw new Error(`hardware/robot.json sha256 ${sha} is not the manifest's ${expected}`);
  }
  return parseHardware(JSON.parse(robotJson) as unknown);
}

/**
 * Differences between a recording's RobotSpec and the hardware export: a
 * recording made from another design than the one the website draws.
 */
export function specMismatches(spec: RobotSpec, g: RobotGeometry): string[] {
  const out: string[] = [];
  const near = (a: number, b: number) => Math.abs(a - b) < 1e-4;
  const pairs: [string, number, number][] = [
    ['base diameter', spec.baseDiameterM, 2 * g.baseRadiusM],
    ['base height', spec.baseHeightM, g.baseHeightM],
    ['neck max', spec.neckMaxM, g.neckMaxM],
    ['head diameter', spec.headDiameterM, 2 * g.headRadiusM],
    ['head height', spec.headHeightM, g.headHeightM],
    ['wheel diameter', spec.wheelDiameterM, 2 * g.wheelRadiusM],
  ];
  for (const [name, a, b] of pairs) if (!near(a, b)) out.push(`${name}: ${a} vs ${b}`);
  return out;
}
