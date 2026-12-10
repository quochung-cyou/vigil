/**
 * The robot hardware export for React: fetched once, verified against its
 * manifest, mirrored into a store. The 3D robot on every page and the
 * Hardware page read it, so the drawing is the design.
 */
import { useEffect } from 'react';
import { create } from 'zustand';
import type { Object3D } from 'three';
import type { AssemblyExport, HardwareExport, HwDevice, RobotGeometry } from '@/data/contract';
import { assetUrl } from '@/data/config';
import { trackedFetch, trackParse, useLoadProgress } from '@/data/load/loadProgress';
import { parseAssembly } from './assembly';
import { CadError, cadPath, checkCadChain, parseCadManifest, type CadManifest } from './cad';
import { parseManifest, sha256Hex, sha256HexBytes, verifiedHardware } from './hardwareExport';

export const HARDWARE_DIR = 'hardware';

export type HardwareStatus = 'idle' | 'loading' | 'ready' | 'error';

type FetchText = (url: string) => Promise<string>;

/** What the stage loader calls each hardware file while it loads. */
function loadLabel(url: string): string {
  if (url.endsWith('robot.json')) return 'Robot design';
  if (url.endsWith('assembly.json')) return 'Robot assembly';
  if (url.endsWith('.glb')) return 'Hardware CAD';
  return 'Hardware manifest';
}

/** Fetch with real progress for the stage loader (the URL is the progress key). */
async function trackedBytes(url: string): Promise<Uint8Array> {
  const label = loadLabel(url);
  const { response, bytes } = await trackedFetch(url, url, label);
  if (!response.ok) {
    useLoadProgress.getState().update(url, { label, phase: 'error', loaded: 0, total: null });
    throw new Error(`Could not fetch ${url}: HTTP ${response.status}`);
  }
  return bytes;
}

const fetchText: FetchText = async (url) => {
  const bytes = await trackedBytes(url);
  return trackParse(url, () => new TextDecoder().decode(bytes));
};

export async function loadHardware(
  url: (file: string) => string,
  get: FetchText = fetchText,
): Promise<HardwareExport> {
  const [manifestText, robotText] = await Promise.all([
    get(url('manifest.json')),
    get(url('robot.json')),
  ]);
  return verifiedHardware(robotText, parseManifest(JSON.parse(manifestText) as unknown));
}

type FetchBytes = (url: string) => Promise<ArrayBuffer>;

const fetchBytes: FetchBytes = async (url) => {
  const bytes = await trackedBytes(url);
  return bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength) as ArrayBuffer;
};

/** The Hardware page's inside: the 3D assembly and the CAD drawn from it. */
export interface HardwareInside {
  assembly: AssemblyExport;
  cad: CadManifest;
  /** Per device id, the parsed GLB (one node per part, named by part id). */
  scenes: Readonly<Record<string, Object3D>>;
}

/**
 * Load the assembly alone, checked against the hardware manifest (written
 * with robot.json): what the pages that draw sensor fields need, without the
 * CAD. Returns it with its sha256, the CAD manifest's link to it.
 */
export async function loadAssembly(
  site: (path: string) => string,
  get: FetchText = fetchText,
): Promise<{ assembly: AssemblyExport; sha256: string }> {
  const at = (file: string) => site(`${HARDWARE_DIR}/${file}`);
  const [manifestText, assemblyText] = await Promise.all([
    get(at('manifest.json')),
    get(at('assembly.json')),
  ]);
  const manifest = parseManifest(JSON.parse(manifestText) as unknown);
  const sha256 = await sha256Hex(assemblyText);
  const want = manifest.outputs['assembly.json'];
  if (sha256 !== want) {
    throw new Error(
      `hardware/assembly.json sha256 ${sha256} is not the manifest's ${String(want)}`,
    );
  }
  return { assembly: parseAssembly(JSON.parse(assemblyText) as unknown), sha256 };
}

/**
 * Load the assembly (`loadAssembly`), the CAD manifest (built from exactly
 * that assembly) and every device GLB (checked against the CAD manifest).
 * Any mismatch is an error.
 */
export async function loadInside(
  site: (path: string) => string,
  get: FetchText = fetchText,
  getBytes: FetchBytes = fetchBytes,
  parseGlb: (bytes: ArrayBuffer) => Promise<Object3D> = async (bytes) =>
    (await import('./cadGlb')).parseCadGlb(bytes),
): Promise<HardwareInside> {
  const [{ assembly, sha256: assemblySha }, cadText] = await Promise.all([
    loadAssembly(site, get),
    get(site(`${HARDWARE_DIR}/cad/manifest.json`)),
  ]);
  const cad = parseCadManifest(JSON.parse(cadText) as unknown);
  checkCadChain(cad, assemblySha);
  const scenes: Record<string, Object3D> = {};
  await Promise.all(
    assembly.devices.map(async (d) => {
      const dev = cad.devices[d.id];
      if (!dev) throw new CadError(`hardware CAD has no device ${d.id}`);
      const url = site(cadPath(dev.glb.file));
      const bytes = await getBytes(url);
      const sha = await sha256HexBytes(bytes);
      if (sha !== dev.glb.sha256) {
        throw new CadError(
          `${dev.glb.file} sha256 ${sha} is not the CAD manifest's ${dev.glb.sha256}`,
        );
      }
      scenes[d.id] = await trackParse(url, () => parseGlb(bytes));
    }),
  );
  return { assembly, cad, scenes };
}

interface HardwareState {
  status: HardwareStatus;
  error: Error | null;
  hardware: HardwareExport | null;
  load: () => void;
  insideStatus: HardwareStatus;
  insideError: Error | null;
  inside: HardwareInside | null;
  /** Fetched only by the Hardware page (the other pages need just the robot). */
  loadInside: () => void;
  assemblyStatus: HardwareStatus;
  assemblyError: Error | null;
  assembly: AssemblyExport | null;
  /** The assembly without the CAD, for the sensor fields drawn on maps. */
  loadAssembly: () => void;
}

const asError = (error: unknown) => (error instanceof Error ? error : new Error(String(error)));

export const useHardwareStore = create<HardwareState>()((set, get) => ({
  status: 'idle',
  error: null,
  hardware: null,
  load: () => {
    const s = get().status;
    if (s === 'loading' || s === 'ready') return;
    set({ status: 'loading', error: null });
    loadHardware((file) => assetUrl(`${HARDWARE_DIR}/${file}`)).then(
      (hardware) => set({ status: 'ready', hardware }),
      (error: unknown) => {
        const e = asError(error);
        console.error(e.message);
        set({ status: 'error', error: e });
      },
    );
  },
  insideStatus: 'idle',
  insideError: null,
  inside: null,
  loadInside: () => {
    const s = get().insideStatus;
    if (s === 'loading' || s === 'ready') return;
    set({ insideStatus: 'loading', insideError: null });
    loadInside((path) => assetUrl(path)).then(
      (inside) => set({ insideStatus: 'ready', inside }),
      (error: unknown) => {
        const e = asError(error);
        console.error(e.message);
        set({ insideStatus: 'error', insideError: e });
      },
    );
  },
  assemblyStatus: 'idle',
  assemblyError: null,
  assembly: null,
  loadAssembly: () => {
    const s = get().assemblyStatus;
    if (s === 'loading' || s === 'ready') return;
    set({ assemblyStatus: 'loading', assemblyError: null });
    loadAssembly((path) => assetUrl(path)).then(
      ({ assembly }) => set({ assemblyStatus: 'ready', assembly }),
      (error: unknown) => {
        const e = asError(error);
        console.error(e.message);
        set({ assemblyStatus: 'error', assemblyError: e });
      },
    );
  },
}));

// Start loading as soon as the bundle runs, so the robot's geometry is there
// before any 3D canvas mounts (no late mount and shader compile in a scene).
if (typeof window !== 'undefined') useHardwareStore.getState().load();

/** Load the export (once) and return its state. */
export function useHardware(): Pick<HardwareState, 'status' | 'error' | 'hardware'> {
  const status = useHardwareStore((s) => s.status);
  const error = useHardwareStore((s) => s.error);
  const hardware = useHardwareStore((s) => s.hardware);
  useEffect(() => useHardwareStore.getState().load(), []);
  return { status, error, hardware };
}

/** Load the inside (once) and return its state. */
export function useHardwareInside(): {
  status: HardwareStatus;
  error: Error | null;
  inside: HardwareInside | null;
} {
  const status = useHardwareStore((s) => s.insideStatus);
  const error = useHardwareStore((s) => s.insideError);
  const inside = useHardwareStore((s) => s.inside);
  useEffect(() => useHardwareStore.getState().loadInside(), []);
  return { status, error, inside };
}

/** Load the assembly alone (once) and return its state. */
export function useHardwareAssembly(): {
  status: HardwareStatus;
  error: Error | null;
  assembly: AssemblyExport | null;
} {
  const status = useHardwareStore((s) => s.assemblyStatus);
  const error = useHardwareStore((s) => s.assemblyError);
  const assembly = useHardwareStore((s) => s.assembly);
  useEffect(() => useHardwareStore.getState().loadAssembly(), []);
  return { status, error, assembly };
}

/** The robot's geometry, or null until the export has loaded. */
export function useRobotGeometry(): RobotGeometry | null {
  const geometry = useHardwareStore((s) => s.hardware?.geometry ?? null);
  useEffect(() => useHardwareStore.getState().load(), []);
  return geometry;
}

/** The devices as products (vigil-hw device records: models and chips), or null until the export has loaded. */
export function useHardwareDevices(): readonly HwDevice[] | null {
  const devices = useHardwareStore((s) => s.hardware?.devices ?? null);
  useEffect(() => useHardwareStore.getState().load(), []);
  return devices;
}
