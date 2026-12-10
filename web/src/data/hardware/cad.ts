/**
 * The hardware CAD (web/public/hardware/cad/, built by tools/cad/build_cad.sh
 * from the vigil-hw assembly export): per device one compressed GLB with a
 * node per part, per part a STEP and an STL, the print checks of the parts
 * we print, and a manifest whose input is the assembly export's sha256. The
 * website refuses CAD built from another export than the one it shows, and a
 * GLB whose bytes differ from the manifest.
 */
import type { NumberTag, PartModel, PartSupply } from '@/data/contract';

export const CAD_SCHEMA = 'vigil-cad/1';
/** Manifest paths are repo-relative; the site serves web/public at its root. */
const PUBLIC_PREFIX = 'web/public/';

export interface CadFile {
  file: string;
  sha256: string;
  bytes: number;
}

export interface CadPrint {
  orientation: string;
  bboxMm: [number, number, number];
  fitsBed: boolean;
  segments: number;
  wallMm: number | null;
  wallOk: boolean;
  overhangMm2: number;
  overhangPct: number;
  supports: boolean;
  ok: boolean;
  /** Key of CadManifest.printProfiles. */
  profile: string;
}

export interface CadPrintProfile {
  name: string;
  material: string;
  nozzle_mm: number;
  layer_mm: number;
  perimeters: number;
  infill: string;
  max_overhang_deg: number;
  bed_mm: [number, number, number];
  note: string;
  minWallMm: number;
}

export interface CadPart {
  label: string;
  model: PartModel;
  supply: PartSupply;
  material: string | null;
  tag: NumberTag;
  datasheet: string | null;
  bboxMm: [number, number, number];
  step: CadFile;
  /** Only for the parts we make (print, cut, machine); bought parts get STEP only. */
  stl: CadFile | null;
  webTriangles: number;
  print?: CadPrint;
}

export interface CadDevice {
  label: string;
  glb: CadFile & { rawBytes: number; triangles: number; materials: string[] };
  parts: Record<string, CadPart>;
}

export interface CadManifest {
  schema: string;
  generator: string;
  tools: Record<string, string>;
  input: { file: string; sha256: string; schema: string };
  printProfiles: Record<string, CadPrintProfile>;
  devices: Record<string, CadDevice>;
  /** How each printed part prints (bed, wall, supports), as design facts. */
  printNotes: { device: string; part: string; text: string }[];
}

export class CadError extends Error {}

function isRecord(v: unknown): v is Record<string, unknown> {
  return typeof v === 'object' && v !== null && !Array.isArray(v);
}

export function parseCadManifest(data: unknown): CadManifest {
  if (!isRecord(data) || data.schema !== CAD_SCHEMA) {
    throw new CadError(`cad/manifest.json: expected schema ${CAD_SCHEMA}`);
  }
  if (!isRecord(data.input) || typeof data.input.sha256 !== 'string') {
    throw new CadError('cad/manifest.json: no input sha256');
  }
  if (!isRecord(data.devices)) throw new CadError('cad/manifest.json: no devices');
  for (const [id, d] of Object.entries(data.devices)) {
    if (!isRecord(d) || !isRecord(d.glb) || !isRecord(d.parts)) {
      throw new CadError(`cad/manifest.json: device ${id} has no GLB or parts`);
    }
  }
  return data as unknown as CadManifest;
}

/** The CAD must be built from exactly the assembly export the page shows. */
export function checkCadChain(cad: CadManifest, assemblySha: string): void {
  if (cad.input.sha256 !== assemblySha) {
    throw new CadError(
      `hardware CAD was built from assembly.json ${cad.input.sha256.slice(0, 12)}…, the export is ${assemblySha.slice(0, 12)}…: rebuild with tools/cad/build_cad.sh`,
    );
  }
}

/** Site path of a manifest file (repo-relative under web/public). */
export function cadPath(file: string): string {
  if (!file.startsWith(PUBLIC_PREFIX)) throw new CadError(`${file} is not under ${PUBLIC_PREFIX}`);
  return file.slice(PUBLIC_PREFIX.length);
}

/** One line on how a part is supplied, for the hover card. */
export function supplyLabel(s: PartSupply): string {
  if (s.type === 'bought') return 'bought';
  const p = s.process;
  switch (p.type) {
    case 'print':
      return `printed · ${p.material}`;
    case 'laserCut':
      return `laser-cut · ${p.material} ${(p.thicknessM * 1000).toFixed(1)} mm`;
    case 'cnc':
      return `machined · ${p.material}`;
  }
}
