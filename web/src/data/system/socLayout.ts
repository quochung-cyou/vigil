/**
 * Where each process sits on its SoC, for drawing: the CPU cores as tiles
 * under the lid and every process as a block on the cores it is pinned to,
 * its footprint by measured memory and its height by measured CPU share.
 *
 * The tiles are a logical floorplan [D], not the silicon's layout (Broadcom
 * publishes none): one tile per core in a 2 × 2 grid. A process pinned to
 * several cores spans their tiles; a process without a CPU plan spans all
 * of them. Pure. Metres in the SoC frame: origin at the centre of the
 * die's top face (DIE_TOP_M above the package bottom), x along the
 * package's first side, z up.
 */
import type { SocProcess } from './systemModel';

export interface CoreTile {
  index: number;
  /** Centre and size of the tile (SoC frame, x, y). */
  at: [number, number];
  size: [number, number];
}

export interface ProcessBlock {
  process: SocProcess;
  /** Centre of the block's footprint (SoC frame, x, y). */
  at: [number, number];
  /** Footprint side, metres. */
  side: number;
  /** Height above the die, metres (0 for a process with no measurement: drawn as an outline). */
  height: number;
}

export interface SocLayout {
  cores: CoreTile[];
  blocks: ProcessBlock[];
}

/**
 * How the SoC is drawn [D]: an organic substrate, the die (this share of
 * the package side) on it, the lid over both. The frame below is the die's
 * top face: substrate plus die thickness above the package's bottom.
 */
export const SUBSTRATE_M = 0.0006;
export const DIE_FRACTION = 0.62;
export const DIE_THICK_M = 0.0002;
export const DIE_TOP_M = SUBSTRATE_M + DIE_THICK_M;

/** Margin between the die edge and the tiles, and between tiles, as a fraction of the side [D]. */
const MARGIN = 0.08;
const GAP = 0.04;
/** Block height: a floor so every measured block reads as solid, plus its CPU share [D]. */
export const BLOCK_FLOOR_M = 0.0003;
export const BLOCK_PER_CPU_M = 0.003;
/** Side of a process with no measurement, as a fraction of the biggest measured block [D]. */
const UNMEASURED_SIDE = 0.42;

/** The tiles that a set of CPUs covers, as one rectangle (the union's bounding box). */
function regionOf(tiles: readonly CoreTile[], cpus: readonly number[] | null) {
  const picked = tiles.filter((t) => cpus === null || cpus.includes(t.index));
  const used = picked.length > 0 ? picked : tiles;
  const x0 = Math.min(...used.map((t) => t.at[0] - t.size[0] / 2));
  const x1 = Math.max(...used.map((t) => t.at[0] + t.size[0] / 2));
  const y0 = Math.min(...used.map((t) => t.at[1] - t.size[1] / 2));
  const y1 = Math.max(...used.map((t) => t.at[1] + t.size[1] / 2));
  return { x0, x1, y0, y1 };
}

function regionKey(cpus: readonly number[] | null): string {
  return cpus === null ? 'all' : [...cpus].sort((a, b) => a - b).join(',');
}

/** Cores of a SoC in a 2-wide grid over a lid of `width` × `depth` metres. */
export function coreTiles(width: number, depth: number, cores: number): CoreTile[] {
  const cols = Math.min(2, cores);
  const rows = Math.ceil(cores / cols);
  const innerW = width * (1 - 2 * MARGIN);
  const innerD = depth * (1 - 2 * MARGIN);
  const gapW = width * GAP;
  const gapD = depth * GAP;
  const tw = (innerW - gapW * (cols - 1)) / cols;
  const td = (innerD - gapD * (rows - 1)) / rows;
  return Array.from({ length: cores }, (_, index) => {
    const c = index % cols;
    const r = Math.floor(index / cols);
    return {
      index,
      at: [-innerW / 2 + tw / 2 + c * (tw + gapW), innerD / 2 - td / 2 - r * (td + gapD)] as [number, number],
      size: [tw, td] as [number, number],
    };
  });
}

export function socLayout(
  width: number,
  depth: number,
  cores: number,
  processes: readonly SocProcess[],
  /** Memory that gets the biggest footprint; pass one value for every SoC so their blocks compare. */
  maxMemoryK = Math.max(1, ...processes.map((p) => p.memoryK ?? 0)),
): SocLayout {
  const tiles = coreTiles(width, depth, cores);
  const groups = new Map<string, SocProcess[]>();
  for (const p of processes) {
    const key = regionKey(p.cpus);
    groups.set(key, [...(groups.get(key) ?? []), p]);
  }
  const blocks: ProcessBlock[] = [];
  for (const group of groups.values()) {
    const r = regionOf(tiles, group[0]?.cpus ?? null);
    const w = r.x1 - r.x0;
    const d = r.y1 - r.y0;
    const n = group.length;
    // One row along the region's long side, each slot as wide as fits.
    const along = w >= d;
    const long = along ? w : d;
    const short = along ? d : w;
    const slot = long / n;
    const biggest = Math.min(short * 0.82, slot * 0.82);
    group.forEach((p, i) => {
      const side =
        p.memoryK !== null ? biggest * Math.sqrt(Math.min(1, p.memoryK / maxMemoryK)) : biggest * UNMEASURED_SIDE;
      const t = -long / 2 + slot * (i + 0.5);
      const cx = (r.x0 + r.x1) / 2;
      const cy = (r.y0 + r.y1) / 2;
      blocks.push({
        process: p,
        at: along ? [cx + t, cy] : [cx, cy - t],
        side,
        height: p.cpuPeakPct !== null ? BLOCK_FLOOR_M + (BLOCK_PER_CPU_M * p.cpuPeakPct) / 100 : 0,
      });
    });
  }
  return { cores: tiles, blocks };
}
