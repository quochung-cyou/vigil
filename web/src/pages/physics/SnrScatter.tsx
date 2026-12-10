import { useMemo } from 'react';
import type { BreathingSample } from '@/data/contract';
import { deviceRole, type DeviceRole } from '@/data/devices/deviceIds';
import { ChartFrame } from '@/charts/ChartFrame';
import { Legend } from '@/charts/Legend';
import { ScatterChart, type ScatterSeries } from '@/charts/ScatterChart';
import { seriesColor, type SeriesSlot } from '@/charts/series';
import { formatNumber, formatRecordingClock } from '@/lib/format';
import { BreathingTable } from '@/dashboard/vitals/BreathingTable';
import { sourceLabel } from '@/dashboard/alarms/severity';

export interface SnrScatterProps {
  samples: readonly BreathingSample[];
  startClockS: number;
}

/** Sources in a fixed slot order, so a sensor keeps its colour whichever ones are present. */
const ROLE_SLOT: Record<DeviceRole, SeriesSlot> = { 'ceiling-node': 1, robot: 2 };

function sourceSlot(source: string): SeriesSlot {
  const role = deviceRole(source);
  return role ? ROLE_SLOT[role] : 3;
}

/** Chest SNR against antenna distance, one series per sensor, a tooltip per mark. */
export function SnrScatter({ samples, startClockS }: SnrScatterProps) {
  const series = useMemo<ScatterSeries[]>(() => {
    const bySource = new Map<string, BreathingSample[]>();
    for (const s of samples) bySource.set(s.source, [...(bySource.get(s.source) ?? []), s]);
    return [...bySource.entries()]
      .map(([source, list]) => ({
        id: source,
        label: sourceLabel(source),
        slot: sourceSlot(source),
        points: list.map((s) => ({
          key: `${s.t}:${source}`,
          x: s.distanceM,
          y: s.snrDb,
          title: formatRecordingClock(startClockS, s.t),
          detail: `${formatNumber(s.rateBpm, 1)} /min estimated · ${formatNumber(s.distanceM, 2)} m`,
        })),
      }))
      .sort((a, b) => a.slot - b.slot)
      .slice(0, 3);
  }, [samples, startClockS]);

  return (
    <ChartFrame
      title="Signal vs distance"
      subtitle="Chest SNR (radar equation), dB"
      legend={
        series.length >= 2 ? (
          <Legend
            items={series.map((s) => ({ label: s.label, color: seriesColor(s.slot), mark: 'dot' }))}
          />
        ) : undefined
      }
      table={() => <BreathingTable samples={samples} startClockS={startClockS} maxHeight={200} />}
    >
      <ScatterChart
        series={series}
        height={132}
        xLabel="Distance, m"
        formatX={(x) => formatNumber(x, 2)}
        formatY={(y) => formatNumber(y, 0)}
        ariaLabel="Radar chest SNR against distance"
      />
    </ChartFrame>
  );
}
