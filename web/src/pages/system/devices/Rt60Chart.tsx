/**
 * Reverberation time of the bedroom per octave band: the image-source model's T30 against
 * the Sabine and Eyring estimates, from bedroom_acoustics.json. Self-contained.
 */
import { ChartFrame } from '@/charts/ChartFrame';
import { DataTable } from '@/charts/DataTable';
import { Legend, type LegendItem } from '@/charts/Legend';
import { LineChart, type LineSeries } from '@/charts/LineChart';
import { niceDomain } from '@/charts/scale';
import { LINE_WIDTH, seriesColor } from '@/charts/series';
import type { BedroomAcoustics } from '@/data/devices/devicesEvidence';
import { useDevicesEvidence } from '@/data/devices/devicesStore';

const bandLabel = (f: number) => (f >= 1000 ? `${f / 1000} kHz` : `${f} Hz`);

const LEGEND: LegendItem[] = [
  {
    label: 'Image-source model (T30)',
    color: seriesColor(1),
    mark: 'line',
    width: LINE_WIDTH.primary,
  },
  { label: 'Sabine', color: seriesColor(2), mark: 'line', width: LINE_WIDTH.reference },
  { label: 'Eyring', color: seriesColor(3), mark: 'line', width: LINE_WIDTH.reference },
];

interface Row {
  band: number;
  t30: number;
  sabine: number;
  eyring: number;
}

export function Rt60ChartFor({ acoustics }: { acoustics: BedroomAcoustics }) {
  const a = acoustics;
  const pts = (v: number[]) => v.map((y, x) => ({ x, y }));
  const series: LineSeries[] = [
    { id: 't30', label: 'Image-source model (T30)', slot: 1, points: pts(a.t30), showPoints: true },
    {
      id: 'sabine',
      label: 'Sabine',
      slot: 2,
      points: pts(a.sabine),
      width: LINE_WIDTH.reference,
      showPoints: true,
    },
    {
      id: 'eyring',
      label: 'Eyring',
      slot: 3,
      points: pts(a.eyring),
      width: LINE_WIDTH.reference,
      showPoints: true,
    },
  ];
  const yDomain = niceDomain(0, Math.max(...a.t30, ...a.sabine, ...a.eyring));
  const rows: Row[] = a.bandsHz.map((band, i) => ({
    band,
    t30: a.t30[i] ?? Number.NaN,
    sabine: a.sabine[i] ?? Number.NaN,
    eyring: a.eyring[i] ?? Number.NaN,
  }));
  const label = (i: number) => {
    const f = a.bandsHz[Math.round(i)];
    return f === undefined ? '' : bandLabel(f);
  };
  return (
    <ChartFrame
      title="Bedroom reverberation time"
      subtitle="Seconds per octave band"
      legend={<Legend items={LEGEND} />}
      note="The model has specular walls and no diffuse scattering, so it decays slower than a furnished room; the STI it gives is a lower bound."
      table={() => (
        <DataTable
          caption="Reverberation time per octave band, seconds"
          rows={rows}
          rowKey={(r) => String(r.band)}
          columns={[
            { key: 'band', header: 'Band', render: (r) => bandLabel(r.band) },
            { key: 't30', header: 'Model T30', align: 'right', render: (r) => r.t30.toFixed(2) },
            { key: 'sabine', header: 'Sabine', align: 'right', render: (r) => r.sabine.toFixed(2) },
            { key: 'eyring', header: 'Eyring', align: 'right', render: (r) => r.eyring.toFixed(2) },
          ]}
        />
      )}
    >
      <LineChart
        series={series}
        xDomain={[0, a.bandsHz.length - 1]}
        yDomain={yDomain}
        xTicks={() =>
          a.bandsHz.map((f, i) => ({ value: i, label: f >= 1000 ? `${f / 1000}k` : String(f) }))
        }
        formatX={label}
        formatY={(y) => `${y.toFixed(2)} s`}
        endLabelId="t30"
        ariaLabel="Bedroom reverberation time per octave band: image-source model, Sabine and Eyring, seconds"
      />
    </ChartFrame>
  );
}

export function Rt60Chart() {
  const { evidence } = useDevicesEvidence();
  return evidence ? <Rt60ChartFor acoustics={evidence.acoustics} /> : null;
}
