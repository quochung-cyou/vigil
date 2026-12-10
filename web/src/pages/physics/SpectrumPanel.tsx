import { useMemo } from 'react';
import type { BreathingSample, RadarTrace } from '@/data/contract';
import { ChartFrame } from '@/charts/ChartFrame';
import { DataTable, type Column } from '@/charts/DataTable';
import type { ChartPoint } from '@/charts/linePath';
import { formatNumber, formatRecordingClock } from '@/lib/format';
import { sourceLabel } from '@/dashboard/alarms/severity';
import { estimateNote, spectrumAt, spectrumPoints } from './spectrum';
import { SpectrumPlot } from './SpectrumPlot';

export interface SpectrumPanelProps {
  traces: readonly RadarTrace[];
  samples: readonly BreathingSample[];
  startClockS: number;
  now: number;
}

const COLUMNS: Column<ChartPoint>[] = [
  { key: 'bpm', header: 'Rate /min', align: 'right', render: (p) => formatNumber(p.x, 2) },
  { key: 'hz', header: 'Frequency Hz', align: 'right', render: (p) => formatNumber(p.x / 60, 4) },
  { key: 'psd', header: 'Power (peak = 1)', align: 'right', render: (p) => formatNumber(p.y, 3) },
];

/** The periodogram the latest estimate was read from, with that estimate and the truth marked. */
export function SpectrumPanel({ traces, samples, startClockS, now }: SpectrumPanelProps) {
  const at = useMemo(() => spectrumAt(traces, samples, now), [traces, samples, now]);
  const points = useMemo(() => (at ? spectrumPoints(at.spectrum) : []), [at]);
  if (!at) return null;
  const note = estimateNote(at.spectrum);
  const subtitle = `${sourceLabel(at.source)} · ${formatRecordingClock(startClockS, at.spectrum.t)}${note ? ` · ${note}` : ''}`;
  return (
    <ChartFrame
      title="Breathing spectrum"
      subtitle={subtitle}
      table={() => (
        <DataTable
          caption="Breathing power spectrum bins"
          columns={COLUMNS}
          rows={points}
          rowKey={(p) => String(p.x)}
          maxHeight={180}
        />
      )}
    >
      <SpectrumPlot
        points={points}
        estimateBpm={at.sample?.rateBpm ?? null}
        truthBpm={at.sample?.truthBpm ?? null}
        height={140}
      />
    </ChartFrame>
  );
}
