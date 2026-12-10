/**
 * Inside the breathing radar: the band-passed chest displacement the
 * pipeline is reading right now, the spectrum behind its latest estimate
 * (marked at the estimated rate), and the estimate against the truth.
 */
import { useMemo } from 'react';
import { ChartFrame } from '@/charts/ChartFrame';
import { DataTable } from '@/charts/DataTable';
import { LineChart } from '@/charts/LineChart';
import { niceTicks } from '@/charts/scale';
import { clockTicks } from '@/charts/timeTicks';
import { spectrumAt, traceWindow } from '@/data/derive/radarTrace';
import { latestAt } from '@/data/store/selectors';
import { useBreathing, usePlaybackTime } from '@/data/store/hooks';
import { useFeedStore } from '@/data/store/feedStore';
import { formatNumber, formatRecordingClock } from '@/lib/format';
import { sourceLabel } from '@/dashboard/alarms/severity';
import { EmptyState } from '@/ui/EmptyState';
import styles from './pov.module.css';

export function RadarPov() {
  const traces = useFeedStore((s) => s.world?.radarTraces ?? null);
  const start = useFeedStore((s) => s.world?.meta.startClockS ?? 0);
  const breathing = useBreathing();
  const t = usePlaybackTime(0.2);
  const win = useMemo(() => (traces ? traceWindow(traces, t, 20) : null), [traces, t]);
  const spectrum = useMemo(
    () => (traces && win ? spectrumAt(traces, win.source, t) : null),
    [traces, win, t],
  );
  if (!traces || traces.length === 0)
    return <EmptyState compact icon="physics" title="No radar traces in this recording" />;
  if (!win) return <EmptyState compact icon="physics" title="Radar not estimating now" />;
  const sample = latestAt(
    breathing.filter((b) => b.source === win.source),
    t,
  );
  const peak = spectrum ? Math.max(...spectrum.points.map((p) => p.y)) : 1;
  const relative = spectrum?.points.map((p) => ({ x: p.x, y: p.y / peak })) ?? [];
  return (
    <div className={styles.pov}>
      <div className={styles.stats}>
        <span>
          <strong>{sample ? formatNumber(sample.rateBpm, 1) : '–'}</strong> estimate /min
        </span>
        <span>
          <strong>{sample ? formatNumber(sample.truthBpm, 1) : '–'}</strong> truth
        </span>
        <span>
          <strong>{sample ? formatNumber(sample.snrDb, 0) : '–'} dB</strong> SNR
        </span>
        <span>
          <strong>{formatNumber(win.distanceM, 2)} m</strong> {sourceLabel(win.source)}
        </span>
      </div>
      <ChartFrame
        title="Chest displacement"
        subtitle="mm, band-passed, last 20 s"
        table={() => (
          <DataTable
            caption="Chest displacement samples"
            columns={[
              { key: 't', header: 'Time', render: (p) => formatRecordingClock(start, p.x) },
              { key: 'y', header: 'mm', align: 'right', render: (p) => formatNumber(p.y, 3) },
            ]}
            rows={win.points.slice(-50)}
            rowKey={(p) => String(p.x)}
            maxHeight={140}
          />
        )}
      >
        <LineChart
          ariaLabel="Chest displacement over the last 20 seconds"
          height={112}
          series={[{ id: 'disp', label: 'Displacement', slot: 1, points: win.points }]}
          xDomain={[t - 20, t]}
          xTicks={(d) => clockTicks(d, start, 3)}
          formatX={(x) => formatRecordingClock(start, x)}
          formatY={(y) => formatNumber(y, 2)}
          referenceY={0}
        />
      </ChartFrame>
      {spectrum ? (
        <ChartFrame
          title="Breathing spectrum"
          subtitle={`relative power · peak ${formatNumber(spectrum.peakBpm, 1)} /min`}
          table={() => (
            <DataTable
              caption="Spectrum bins"
              columns={[
                { key: 'x', header: 'Rate /min', render: (p) => formatNumber(p.x, 1) },
                {
                  key: 'y',
                  header: 'Relative power',
                  align: 'right',
                  render: (p) => formatNumber(p.y, 3),
                },
              ]}
              rows={relative.filter((_, i) => i % 4 === 0)}
              rowKey={(p) => String(p.x)}
              maxHeight={140}
            />
          )}
        >
          <LineChart
            ariaLabel="Power spectrum of the chest displacement in breaths per minute"
            height={104}
            series={[{ id: 'psd', label: 'Relative power', slot: 1, points: relative, area: true }]}
            xDomain={[6, 40]}
            yDomain={[0, 1]}
            xTicks={(d) => niceTicks(d[0], d[1], 4).map((v) => ({ value: v, label: `${v}` }))}
            formatX={(x) => `${formatNumber(x, 1)} /min`}
            formatY={(y) => formatNumber(y, 2)}
            playheadX={spectrum.peakBpm}
          />
        </ChartFrame>
      ) : null}
    </div>
  );
}
