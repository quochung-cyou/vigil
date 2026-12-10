/**
 * The robot's headline numbers for the Hardware page, all from the hardware
 * export: dimensions from the design, mass as a design target with its
 * ballast share, stability and the dome check from vigil-hw's computation.
 */
import type { HardwareExport } from '@/data/contract';
import { numberByLabel, RIM_LOAD_LABEL } from './bom';

export interface RobotReadout {
  massTargetKg: number;
  ballastKg: number;
  ballastShare: number;
  footprintDiameterM: number;
  heightRangeM: readonly [number, number];
  maxSpeedRoomMS: number;
  maxSpeedCorridorMS: number;
  /** ½ m v² at the room speed limit, joules. */
  kineticEnergyRoomJ: number;
  /** Lowest horizontal acceleration that tips it (neck extended). */
  tipAccelM_S2: number;
  rimTipLoadN: number;
  clutchNm: number;
}

export function robotReadout(hw: HardwareExport): RobotReadout {
  const g = hw.geometry;
  const room = numberByLabel(hw.limits, 'Speed limit in rooms').value;
  const corridor = numberByLabel(hw.limits, 'Speed limit in empty corridors').value;
  const tip = Math.min(
    numberByLabel(hw.stability, 'Acceleration to tip, neck retracted').value,
    numberByLabel(hw.stability, 'Acceleration to tip, neck extended').value,
  );
  return {
    massTargetKg: hw.mass.targetKg,
    ballastKg: hw.mass.ballastKg,
    ballastShare: hw.mass.ballastKg / hw.mass.targetKg,
    footprintDiameterM: 2 * g.baseRadiusM,
    heightRangeM: [g.overallHeightM[0], g.overallHeightM[1]],
    maxSpeedRoomMS: room,
    maxSpeedCorridorMS: corridor,
    kineticEnergyRoomJ: 0.5 * hw.mass.targetKg * room * room,
    tipAccelM_S2: tip,
    rimTipLoadN: numberByLabel(hw.stability, RIM_LOAD_LABEL).value,
    clutchNm: numberByLabel(hw.stability, 'Neck clutch release torque').value,
  };
}
