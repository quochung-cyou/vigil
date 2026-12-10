/**
 * The robot's bill of materials and the numbers the Hardware page shows,
 * straight from the hardware export (vigil-hw). Every figure keeps its tag
 * (datasheet, design, allocation, computed, measured in simulation).
 */
import type {
  BomLineView,
  DatasheetView,
  HardwareExport,
  HwNumber,
  NumberTag,
  SensorKind,
} from '@/data/contract';

export const SENSOR_KIND_LABEL: Record<SensorKind, string> = {
  CeilingCamera: 'Ceiling camera',
  Radar60GHz: '60 GHz radar',
  Lidar: 'LiDAR',
  DepthCamera: 'Depth camera',
  MicArray: 'Microphone array',
  RobotCamera: 'Robot camera',
};

export const TAG_LABEL: Record<NumberTag, string> = {
  Datasheet: 'datasheet',
  Design: 'design',
  Allocation: 'allocation',
  Computed: 'computed',
  MeasuredSim: 'measured in simulation',
};

export type BomStatus = 'verified' | 'partial' | 'pending' | 'unused';

/** One status class per BOM line, from its status text. */
export function bomStatus(line: BomLineView): BomStatus {
  const s = line.status.toLowerCase();
  if (s.includes('not used')) return 'unused';
  if (s === 'verified') return 'verified';
  if (s.includes('verified')) return 'partial';
  return 'pending';
}

/** The one fact a BOM row shows beside its part: the first clause of its key spec (vigil-hw). */
export function keyFact(line: BomLineView): string {
  return line.keySpec.split(';')[0]?.trim() ?? '';
}

export interface BomRow {
  key: string;
  line: BomLineView;
  status: BomStatus;
  sources: DatasheetView[];
}

export function bomRows(hw: HardwareExport): BomRow[] {
  const byId = new Map(hw.datasheets.map((d) => [d.id, d]));
  return hw.bom.map((line) => ({
    key: line.subsystem,
    line,
    status: bomStatus(line),
    sources: line.datasheets.flatMap((id) => {
      const d = byId.get(id);
      return d ? [d] : [];
    }),
  }));
}

/** A published number by its label; throws if the export lacks it. */
export function numberByLabel(list: readonly HwNumber[], label: string): HwNumber {
  const n = list.find((x) => x.label === label);
  if (!n) throw new Error(`hardware export: no number "${label}"`);
  return n;
}

export const RIM_LOAD_LABEL = 'Vertical load on the dome rim that tips it';
