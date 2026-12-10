import { useMemo } from 'react';
import type { BreathingSample } from '@/data/contract';
import { ChartFrame } from '@/charts/ChartFrame';
import { Legend, type LegendItem } from '@/charts/Legend';
import { LineChart, type LineBand, type LineSeries } from '@/charts/LineChart';
import { extent, niceDomain } from '@/charts/scale';
import { LINE_WIDTH, seriesColor } from '@/charts/series';
import { clockTicks } from '@/charts/timeTicks';
import { usePlaybackStore } from '@/data/store/playbackStore';
import type { TimeRange } from '@/data/timeline/clock';
import { formatNumber, formatRecordingClock } from '@/lib/format';
import { BreathingTable } from './BreathingTable';
import {
  BREATHING_MAX_GAP_S,
  breathingSeries,
  sampleAt,
  sampleDetail,
  samplesUntil,
} from './breathingSeries';

export interface BreathingChartProps {
  /** One resident's samples, ascending. */
  samples: readonly BreathingSample[];
  range: TimeRange;
  startClockS: number;
  /** Playback time: later samples are not shown yet; drawn as the playhead. Null shows all. */
  now: number | null;
  height?: number;
  title?: string;
}

const LEGEND: LegendItem[] = [
  { label: 'Radar estimate', color: seriesColor(1), mark: 'line', width: LINE_WIDTH.primary },
  { label: 'Error', color: seriesColor(1), mark: 'rect' },
  { label: 'Simulator truth', color: seriesColor(2), mark: 'line', width: LINE_WIDTH.reference },
];

/**
 * Breathing rate over time: the radar's estimate against the simulator's exact
 * rate, with the estimate's error (the span between them) shaded.
 */
export function BreathingChart({
  samples,
  range,
  startClockS,
  now,
  height = 170,
  title = 'Breathing rate',
}: BreathingChartProps) {
  const visible = useMemo(
    () => (now === null ? [...samples] : samplesUntil(samples, now)),
    [samples, now],
  );
  // The y range comes from the whole night so the axis does not move while playing.
  const yDomain = useMemo(() => {
    const e = extent(samples.flatMap((s) => [s.rateBpm, s.truthBpm])) ?? [10, 20];
    return niceDomain(e[0], e[1], 4, 0.1);
  }, [samples]);
  const { series, bands } = useMemo<{ series: LineSeries[]; bands: LineBand[] }>(() => {
    const s = breathingSeries(visible);
    return {
      series: [
        { id: 'estimate', label: 'Radar estimate', slot: 1, points: s.estimate, showPoints: true },
        {
          id: 'truth',
          label: 'Simulator truth',
          slot: 2,
          points: s.truth,
          width: LINE_WIDTH.reference,
        },
      ],
      bands: [{ id: 'error', slot: 1, points: s.error }],
    };
  }, [visible]);

  return (
    <ChartFrame
      title={title}
      subtitle="Breaths per minute"
      legend={<Legend items={LEGEND} />}
      table={() => (
        <BreathingTable samples={visible} startClockS={startClockS} maxHeight={height + 40} />
      )}
    >
      <LineChart
        series={series}
        bands={bands}
        xDomain={[range.start, range.end]}
        yDomain={yDomain}
        height={height}
        xTicks={(domain, w) => clockTicks(domain, startClockS, Math.max(2, Math.floor(w / 78)))}
        formatX={(x) => formatRecordingClock(startClockS, x)}
        formatY={(y) => formatNumber(y, Number.isInteger(y) ? 0 : 1)}
        maxGap={BREATHING_MAX_GAP_S}
        endLabelId="estimate"
        playheadX={now}
        onPick={(x) => usePlaybackStore.getState().seek(x)}
        ariaLabel={`${title}: radar estimate, its error and the simulator truth, breaths per minute`}
        tooltipFooter={(x) => {
          const s = sampleAt(visible, x);
          return s ? sampleDetail(s) : undefined;
        }}
      />
    </ChartFrame>
  );
}
