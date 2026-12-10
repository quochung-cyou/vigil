import type { HardwareExport, PowerLoad } from '@/data/contract';
import { formatNumber } from '@/lib/format';
import { Panel } from '@/ui/Panel';
import { InfoHint } from '@/dashboard/devices/InfoHint';
import { numberByLabel, TAG_LABEL } from './bom';
import styles from './HardwarePanels.module.css';

const W = 300;
const H = 54;

function Bar({
  loads,
  pick,
  total,
}: {
  loads: readonly PowerLoad[];
  pick: (l: PowerLoad) => number;
  total: number;
}) {
  return (
    <span className={styles.bar}>
      {loads
        .filter((l) => pick(l) > 0)
        .map((l) => (
          <span
            key={l.load}
            className={styles.seg}
            data-tag={l.tag}
            style={{ width: `${(100 * pick(l)) / total}%` }}
            title={`${l.load}: ${formatNumber(pick(l), 2)} W (${TAG_LABEL[l.tag]})`}
          />
        ))}
    </span>
  );
}

/** Power budget by mode and the battery's dock charge, from vigil-hw. */
export function PowerPanel({ hardware }: { hardware: HardwareExport }) {
  const { power, battery } = hardware;
  const docked = numberByLabel(power.totals, 'Docked night watch');
  const awake = numberByLabel(power.totals, 'Awake, standing');
  const loadSum = (pick: (l: PowerLoad) => number) => power.loads.reduce((s, l) => s + pick(l), 0);
  const scale = Math.max(
    loadSum((l) => l.awakeW),
    1e-6,
  );
  const curve = battery.chargeCurve;
  const maxA = Math.max(...curve.map((p) => p[1]), 1e-6);
  const pts = curve.map(
    ([soc, a]) => `${(soc * W).toFixed(1)},${(H - 2 - (a / maxA) * (H - 6)).toFixed(1)}`,
  );
  const energy = numberByLabel(battery.numbers, 'Battery energy');
  const runtime = numberByLabel(power.totals, 'Run time awake, standing, full to empty');
  return (
    <Panel
      title="Power and battery"
      aside={
        <InfoHint label="About the power budget">
          {power.loads.map((l) => (
            <span key={l.load} className={styles.detail}>
              {`${l.load}: ${formatNumber(l.dockedW, 2)} / ${formatNumber(l.awakeW, 2)} W · ${TAG_LABEL[l.tag]} · ${l.source}`}
            </span>
          ))}
          {power.totals.map((t) => (
            <span
              key={t.label}
              className={styles.detail}
            >{`${t.label}: ${formatNumber(t.value, 1)} ${t.unit} (${t.source})`}</span>
          ))}
        </InfoHint>
      }
    >
      <div className={styles.bars}>
        <div className={styles.barRow}>
          <span>Docked</span>
          <Bar loads={power.loads} pick={(l) => l.dockedW} total={scale} />
          <span>{`${formatNumber(docked.value, 1)} W`}</span>
        </div>
        <div className={styles.barRow}>
          <span>Awake</span>
          <Bar loads={power.loads} pick={(l) => l.awakeW} total={scale} />
          <span>{`${formatNumber(awake.value, 1)} W`}</span>
        </div>
      </div>
      <svg
        className={styles.curve}
        viewBox={`0 0 ${W} ${H}`}
        preserveAspectRatio="none"
        role="img"
        aria-label="Dock charge current against state of charge"
      >
        <path className={styles.curveArea} d={`M0,${H} L${pts.join(' L')} L${W},${H} Z`} />
        <path className={styles.curveLine} d={`M${pts.join(' L')}`} />
      </svg>
      <div className={styles.legend}>
        {`${battery.layout} ${battery.cell} · ${formatNumber(energy.value, 0)} Wh · CC-CV charge current vs state of charge · ${formatNumber(runtime.value, 1)} h awake on a charge`}
      </div>
    </Panel>
  );
}
