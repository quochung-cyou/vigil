import { useMemo } from 'react';
import type { BreathingSample } from '@/data/contract';
import { ChartFrame } from '@/charts/ChartFrame';
import { LineChart, type LineSeries } from '@/charts/LineChart';
import { extent } from '@/charts/scale';
import { clockTicks } from '@/charts/timeTicks';
import { usePlaybackStore } from '@/data/store/playbackStore';
import type { TimeRange } from '@/data/timeline/clock';
import { formatRecordingClock, formatSigned } from '@/lib/format';
import { BreathingTable } from '@/dashboard/vitals/BreathingTable';
import { BREATHING_MAX_GAP_S, sampleAt, sampleDetail } from '@/dashboard/vitals/breathingSeries';

export interface ErrorChartProps {
  samples: readonly BreathingSample[];
  range: TimeRange;
  startClockS: number;
  now: number;
}

/** Estimate minus truth over the night: one series, a zero reference, no legend. */
export function ErrorChart({ samples, range, startClockS, now }: ErrorChartProps) {
  const series = useMemo<LineSeries[]>(
    () => [
      {
        id: 'error',
        label: 'Estimate − truth',
        slot: 1,
        points: samples.map((s) => ({ x: s.t, y: s.rateBpm - s.truthBpm })),
        showPoints: true,
      },
    ],
    [samples],
  );
  const yDomain = useMemo((): [number, number] => {
    const e = extent(samples.map((s) => s.rateBpm - s.truthBpm)) ?? [-1, 1];
    const m = Math.max(1, Math.ceil(Math.max(Math.abs(e[0]), Math.abs(e[1])) * 2) / 2);
    return [-m, m];
  }, [samples]);
  return (
    <ChartFrame
      title="Estimate error"
      subtitle="Radar − simulator truth, breaths/min"
      table={() => <BreathingTable samples={samples} startClockS={startClockS} maxHeight={200} />}
    >
      <LineChart
        series={series}
        xDomain={[range.start, range.end]}
        yDomain={yDomain}
        height={124}
        xTicks={(d, w) => clockTicks(d, startClockS, Math.max(2, Math.floor(w / 78)))}
        formatX={(x) => formatRecordingClock(startClockS, x)}
        formatY={(y) => formatSigned(y, 1)}
        maxGap={BREATHING_MAX_GAP_S}
        referenceY={0}
        playheadX={now}
        onPick={(x) => usePlaybackStore.getState().seek(x)}
        ariaLabel="Breathing estimate error over time"
        tooltipFooter={(x) => {
          const s = sampleAt(samples, x);
          return s ? sampleDetail(s) : undefined;
        }}
      />
    </ChartFrame>
  );
}
