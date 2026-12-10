/**
 * The hardware the System page draws, from the hardware CAD: every board,
 * chip package, connector and housing of the devices the product runs on, as
 * vigil-hw places them (public/hardware/assembly.json) and as tools/cad builds
 * them (the device GLBs, one node per part and per feature). The page keeps
 * no numbers of its own: a part's size, place, label and source are the
 * export's, its body is the CAD node of the same name, and the SoC's die is
 * measured on that node.
 *
 * Frames: metres. A part's `at` is the centre of its bottom face in its
 * parent's frame (a part's children sit on its top face, z = 0 there), its
 * turn `rpy` the export's (R = Rz·Ry·Rx); the device frame is the export's
 * (see each device's `frame`).
 */
import { Box3, Euler, Matrix4, Mesh, Vector3, type Material, type Object3D } from 'three';
import type { AsmFeature, AsmPart, AssemblyExport, DeviceAssembly, NumberTag, PartModel } from '@/data/contract';
import { bodyOrigin, deviceById } from '@/data/hardware/assembly';
import type { Vec3 } from '@/lib/vec';

export interface HwSource {
  tag: NumberTag;
  /** Datasheet index id and figure, the drawing, or the design reason. */
  ref: string;
}

/**
 * What a part does on the page: housings open (they hide while their device is
 * framed), a lidded flip-chip is the SoC whose lid lifts off its die.
 */
export type PartKind = 'housing' | 'board' | 'module' | 'camera' | 'irLed' | 'soc' | 'chip' | 'connector';

/** The CAD node a part is drawn from: the device GLB and the node's name in it. */
export interface CadRef {
  device: string;
  node: string;
}

export interface Part {
  /** The export's part id, or `<part>.<feature>` for a feature (the CAD node's name). */
  id: string;
  label: string;
  kind: PartKind;
  at: Vec3;
  /** Envelope x, y, height, in the part's own frame. */
  size: Vec3;
  rpy: Vec3;
  source: HwSource;
  cad: CadRef;
  /** The SoC's die under its lid, measured on the CAD node (part frame from its bottom face). */
  die?: { centre: [number, number]; size: [number, number]; topM: number };
  children?: Part[];
}

/** A device the page shows: its parts in the device frame. */
export interface DeviceHardware {
  id: HardwareId;
  label: string;
  frame: string;
  parts: Part[];
}

export type HardwareId = 'room-node' | 'ceiling-radar' | 'robot-compute' | 'pendant';

/**
 * The CAD device each System device is drawn from and which of its parts (null:
 * all of them). The robot itself is drawn by the stage; the page opens only its
 * two computers, the main computer and the safety controller.
 */
const FROM_CAD: Record<HardwareId, { device: string; parts: readonly string[] | null; label?: string }> = {
  'room-node': { device: 'room-node', parts: null },
  'ceiling-radar': { device: 'ceiling-radar', parts: null },
  'robot-compute': { device: 'robot', parts: ['pi5', 'tms570'], label: 'Robot compute' },
  pendant: { device: 'pendant', parts: null },
};

const HOUSINGS: readonly PartModel[] = ['Enclosure', 'Lens', 'Shell', 'Dome'];

function partKind(p: AsmPart): PartKind {
  if (HOUSINGS.includes(p.model)) return 'housing';
  if (p.model === 'Board' || p.model === 'Hat') return 'board';
  if (p.model === 'CameraModule') return 'camera';
  if (p.model === 'IrLed') return 'irLed';
  return 'module';
}

/** The features the page names: chips, connectors and headers whose record says what they are. */
function featureKind(f: AsmFeature): PartKind | null {
  if (!f.label) return null;
  if (f.kind === 'Chip') return f.form === 'LiddedFlipChip' ? 'soc' : 'chip';
  if (f.kind === 'Connector' || f.kind === 'Header') return 'connector';
  return null;
}

function partSource(p: AsmPart): HwSource {
  if (p.supply.type === 'bought') return { tag: p.tag, ref: p.supply.drawing };
  const dim = p.dims.find((d) => d.source.length > 0);
  if (!dim) throw new Error(`hardware export: ${p.id} is made by us and cites no dimension`);
  return { tag: p.tag, ref: dim.source };
}

const turn = (rpy: Vec3) => new Matrix4().makeRotationFromEuler(new Euler(rpy[0], rpy[1], rpy[2], 'ZYX'));

/** Bottom-face centre of a box centred at `c`, turned by `rpy`, `h` tall. */
function bottomOf(c: Vector3, rpy: Vec3, h: number): Vec3 {
  const down = new Vector3(0, 0, -h / 2).applyMatrix4(turn(rpy));
  return [c.x + down.x, c.y + down.y, c.z + down.z];
}

/** A node of a device GLB by its glTF name (the loader keeps it in userData; three.js strips the '.'). */
export function cadNode(scene: Object3D, name: string): Object3D {
  let hit: Object3D | null = null;
  scene.traverse((o) => {
    if (!hit && o.userData.name === name) hit = o;
  });
  if (!hit) throw new Error(`the hardware CAD has no node ${name}`);
  return hit;
}

function materialsOf(m: Mesh): Material[] {
  return Array.isArray(m.material) ? m.material : [m.material];
}

/** The meshes of a CAD node drawn in one palette material ('lid', 'die', …). */
export function meshesIn(node: Object3D, material: string): Mesh[] {
  const out: Mesh[] = [];
  node.traverse((o) => {
    if (!(o instanceof Mesh)) return;
    const m = o as Mesh;
    if (materialsOf(m).some((x) => x.name === material)) out.push(m);
  });
  return out;
}

/** The die of a lidded flip-chip, from its CAD node (the scene's frame is the part's). */
function measureDie(scene: Object3D, node: string, f: AsmFeature): NonNullable<Part['die']> {
  if (f.rpyRad?.some((a) => a !== 0)) throw new Error(`${node}: a turned SoC is not measured`);
  scene.updateMatrixWorld(true);
  const dies = meshesIn(cadNode(scene, node), 'die');
  if (dies.length === 0) throw new Error(`the hardware CAD's ${node} has no die`);
  const box = new Box3();
  for (const m of dies) box.expandByObject(m, true);
  const bottom = f.posM[2] - f.sizeM[2] / 2;
  return {
    centre: [(box.min.x + box.max.x) / 2 - f.posM[0], (box.min.y + box.max.y) / 2 - f.posM[1]],
    size: [box.max.x - box.min.x, box.max.y - box.min.y],
    topM: box.max.z - bottom,
  };
}

function featurePart(p: AsmPart, f: AsmFeature, kind: PartKind, device: string, scene: Object3D): Part {
  const node = `${p.id}.${f.id}`;
  cadNode(scene, node);
  const rpy: Vec3 = f.rpyRad ?? [0, 0, 0];
  // Children sit in their parent's top-face frame: the part frame raised by half its height.
  const c = new Vector3(f.posM[0], f.posM[1], f.posM[2] - p.sizeM[2] / 2);
  return {
    id: node,
    label: f.label ?? f.id,
    kind,
    at: bottomOf(c, rpy, f.sizeM[2]),
    size: f.sizeM,
    rpy,
    source: { tag: f.tag, ref: f.source },
    cad: { device, node },
    ...(kind === 'soc' ? { die: measureDie(scene, node, f) } : {}),
  };
}

function topPart(d: DeviceAssembly, p: AsmPart, scene: Object3D): Part {
  cadNode(scene, p.id);
  const o = bodyOrigin(d, p.body, d.neckM);
  const c = new Vector3(o[0] + p.posM[0], o[1] + p.posM[1], o[2] + p.posM[2]);
  const children = p.features.flatMap((f) => {
    const kind = featureKind(f);
    return kind ? [featurePart(p, f, kind, d.id, scene)] : [];
  });
  return {
    id: p.id,
    label: p.label,
    kind: partKind(p),
    at: bottomOf(c, p.rpyRad, p.sizeM[2]),
    size: p.sizeM,
    rpy: p.rpyRad,
    source: partSource(p),
    cad: { device: d.id, node: p.id },
    ...(children.length ? { children } : {}),
  };
}

/** Every device the page draws, from the assembly export and the device GLBs built from it. */
export function systemHardware(
  assembly: AssemblyExport,
  scenes: Readonly<Record<string, Object3D>>,
): Record<HardwareId, DeviceHardware> {
  const one = (id: HardwareId): DeviceHardware => {
    const from = FROM_CAD[id];
    const d = deviceById(assembly, from.device);
    const scene = scenes[from.device];
    if (!scene) throw new Error(`the hardware CAD has no GLB for ${from.device}`);
    const parts = from.parts
      ? from.parts.map((pid) => {
          const p = d.parts.find((x) => x.id === pid);
          if (!p) throw new Error(`hardware export: ${from.device} has no part ${pid}`);
          return p;
        })
      : d.parts;
    return { id, label: from.label ?? d.label, frame: d.frame, parts: parts.map((p) => topPart(d, p, scene)) };
  };
  return {
    'room-node': one('room-node'),
    'ceiling-radar': one('ceiling-radar'),
    'robot-compute': one('robot-compute'),
    pendant: one('pendant'),
  };
}

/** Every part of a tree, depth first. */
export function allParts(parts: readonly Part[]): Part[] {
  return parts.flatMap((p) => [p, ...allParts(p.children ?? [])]);
}

/** CPU cores of the BCM2712 (rpi5-brief p.1: 4× Cortex-A76 at 2.4 GHz). */
export const PI5_CORES = 4;
