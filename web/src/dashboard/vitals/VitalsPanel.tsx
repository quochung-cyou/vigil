import { latestAt } from '@/data/store/selectors';
import { useBreathingFor } from '@/data/store/derivedHooks';
import { useFeedStore } from '@/data/store/feedStore';
import { usePlaybackTime } from '@/data/store/hooks';
import { formatNumber, formatRecordingClock } from '@/lib/format';
import { StatTile } from '@/ui/StatTile';
import { sourceLabel } from '@/dashboard/alarms/severity';
import { BreathingChart } from './BreathingChart';
import { estimateDelta } from './breathingSeries';
import styles from './VitalsPanel.module.css';

export interface VitalsPanelProps {
  residentId: string;
  chartHeight?: number;
}

/** Latest breathing estimate as a stat tile, with the night's estimates as a chart. */
export function VitalsPanel({ residentId, chartHeight }: VitalsPanelProps) {
  const samples = useBreathingFor(residentId);
  const range = useFeedStore((s) => s.range);
  const start = useFeedStore((s) => s.world?.meta.startClockS ?? 0);
  const t = usePlaybackTime(0.5);
  const latest = latestAt(samples, t);
  const delta = latest ? estimateDelta(latest) : null;

  return (
    <div className={styles.vitals}>
      <StatTile
        label="Breathing rate"
        value={latest ? formatNumber(latest.rateBpm, 1) : '–'}
        unit="/min"
        delta={
          delta ? { text: delta.text, direction: delta.direction, favourable: null } : undefined
        }
        footnote={
          latest
            ? `${sourceLabel(latest.source)} · ${formatRecordingClock(start, latest.t)}`
            : 'No estimate yet'
        }
      />
      <BreathingChart
        samples={samples}
        range={range}
        startClockS={start}
        now={t}
        height={chartHeight}
      />
    </div>
  );
}
