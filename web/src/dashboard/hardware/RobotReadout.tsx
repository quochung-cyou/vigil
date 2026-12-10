import type { HardwareExport } from '@/data/contract';
import { formatNumber } from '@/lib/format';
import { Panel } from '@/ui/Panel';
import { StatTile } from '@/ui/StatTile';
import { robotReadout } from './robotReadout';
import styles from './RobotReadout.module.css';

/** Size, mass, speed and stability of the robot, from vigil-hw's design and its computed checks. */
export function RobotReadout({ hardware }: { hardware: HardwareExport }) {
  const r = robotReadout(hardware);
  return (
    <Panel title={hardware.robotName}>
      <div className={styles.grid}>
        <StatTile
          label="Mass"
          value={formatNumber(r.massTargetKg, 0)}
          unit="kg"
          footnote={`design target · ${formatNumber(r.ballastShare * 100, 0)} % ballast`}
        />
        <StatTile
          label="Footprint"
          value={`Ø ${formatNumber(r.footprintDiameterM * 1000, 0)}`}
          unit="mm"
          footnote="design"
        />
        <StatTile
          label="Height"
          value={`${formatNumber(r.heightRangeM[0], 2)}–${formatNumber(r.heightRangeM[1], 2)}`}
          unit="m"
          footnote="neck parked / extended"
        />
        <StatTile
          label="Top speed"
          value={`${formatNumber(r.maxSpeedRoomMS, 1)} / ${formatNumber(r.maxSpeedCorridorMS, 1)}`}
          unit="m/s"
          footnote="room / corridor · design"
        />
        <StatTile
          label="Tips at"
          value={formatNumber(r.tipAccelM_S2, 1)}
          unit="m/s²"
          footnote="computed · braking is 1.0"
        />
        <StatTile
          label="Dome is not a seat"
          value={formatNumber(r.rimTipLoadN, 0)}
          unit="N"
          footnote="computed · rim load that tips it"
        />
        <StatTile
          label="Neck clutch"
          value={formatNumber(r.clutchNm, 1)}
          unit="N·m"
          footnote="computed · releases before tipping"
        />
        <StatTile
          label="Energy at room speed"
          value={formatNumber(r.kineticEnergyRoomJ, 1)}
          unit="J"
          footnote="½ m v²"
        />
      </div>
    </Panel>
  );
}
