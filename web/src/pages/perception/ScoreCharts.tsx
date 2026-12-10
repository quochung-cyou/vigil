/**
 * Frame-level scores on the held-out test split, FP32 beside INT8 (the
 * series colour follows the variant, in the scorer's order), and latency:
 * the test split's p50/p95 per variant and the night's per-frame
 * distribution. Every chart has a table view.
 */
import { ChartFrame } from '@/charts/ChartFrame';
import { DataTable } from '@/charts/DataTable';
import { Legend } from '@/charts/Legend';
import { seriesColor, type SeriesSlot } from '@/charts/series';
import { formatNumber } from '@/lib/format';
import { ColumnChart } from './ColumnChart';
import { HBarChart, type BarSeries } from './HBarChart';
import type { LatencyView, VariantView } from './perceptionView';

const slotOf = (i: number) => Math.min(3, i + 1) as SeriesSlot;

function variantSeries(views: readonly VariantView[]): BarSeries[] {
  return views.map((v, i) => ({ id: v.variant, label: v.label, slot: slotOf(i) }));
}

function VariantLegend({ views }: { views: readonly VariantView[] }) {
  return (
    <Legend
      items={views.map((v, i) => ({ label: v.label, color: seriesColor(slotOf(i)), mark: 'rect' }))}
    />
  );
}

const CLASS_LABEL: Record<string, string> = {
  background: 'Background',
  bed: 'Bed',
  furniture: 'Furniture',
  person: 'Person',
  walker: 'Walking aid',
  robot: 'Robot',
};

const f3 = (v: number) => formatNumber(v, 3);

export function IouByClass({ views, shipped }: { views: readonly VariantView[]; shipped: number }) {
  const classes = (views[0]?.scores.segmentationIou ?? []).map((c) => c.class);
  const rows = classes.map((name) => ({
    key: name,
    label: CLASS_LABEL[name] ?? name,
    values: views.map((v) => v.scores.segmentationIou.find((c) => c.class === name)?.value ?? 0),
  }));
  return (
    <ChartFrame
      title="Segmentation by class"
      subtitle="Intersection over union per pixel class, held-out test split"
      legend={<VariantLegend views={views} />}
      table={() => (
        <DataTable
          caption="Segmentation IoU per class and variant"
          rows={rows}
          rowKey={(r) => r.key}
          columns={[
            { key: 'c', header: 'Class', render: (r) => r.label },
            ...views.map((v, i) => ({
              key: v.variant,
              header: v.label,
              align: 'right' as const,
              render: (r: (typeof rows)[number]) => f3(r.values[i] ?? 0),
            })),
          ]}
        />
      )}
    >
      <HBarChart
        series={variantSeries(views)}
        rows={rows}
        domain={[0, 1]}
        format={f3}
        formatTick={(v) => formatNumber(v, 1)}
        labelSeries={shipped}
        labelWidth={96}
        ariaLabel="Segmentation IoU per class, FP32 and INT8"
      />
    </ChartFrame>
  );
}

export function VariantScoresChart({
  views,
  shipped,
}: {
  views: readonly VariantView[];
  shipped: number;
}) {
  const rows = [
    { key: 'miou', label: 'Mean IoU', values: views.map((v) => v.scores.meanIou) },
    { key: 'pck05', label: 'Keypoints PCK@0.05', values: views.map((v) => v.scores.pck005) },
    { key: 'pck10', label: 'Keypoints PCK@0.10', values: views.map((v) => v.scores.pck010) },
    { key: 'post', label: 'Posture accuracy', values: views.map((v) => v.scores.postureAccuracy) },
  ];
  return (
    <ChartFrame
      title="INT8 against FP32"
      subtitle="Same network, static post-training quantisation; held-out test split"
      legend={<VariantLegend views={views} />}
      note={views.find((v) => v.model.int8)?.model.name}
      table={() => (
        <DataTable
          caption="Frame-level scores per variant"
          rows={rows}
          rowKey={(r) => r.key}
          columns={[
            { key: 'm', header: 'Score', render: (r) => r.label },
            ...views.map((v, i) => ({
              key: v.variant,
              header: v.label,
              align: 'right' as const,
              render: (r: (typeof rows)[number]) => f3(r.values[i] ?? 0),
            })),
          ]}
        />
      )}
    >
      <HBarChart
        series={variantSeries(views)}
        rows={rows}
        domain={[0, 1]}
        format={f3}
        formatTick={(v) => formatNumber(v, 1)}
        labelSeries={shipped}
        labelWidth={140}
        ariaLabel="Mean IoU, keypoint PCK and posture accuracy, FP32 and INT8"
      />
    </ChartFrame>
  );
}

export function LatencyCharts({
  views,
  shipped,
  night,
  cpu,
  binMs,
}: {
  views: readonly VariantView[];
  shipped: number;
  night: LatencyView;
  cpu: string;
  binMs: number;
}) {
  const ms = (v: number) => `${formatNumber(v, 1)} ms`;
  const rows = [
    { key: 'p50', label: 'Median', values: views.map((v) => v.scores.latencyMsP50) },
    { key: 'p95', label: '95th percentile', values: views.map((v) => v.scores.latencyMsP95) },
  ];
  const top = Math.ceil(Math.max(...rows.flatMap((r) => r.values)) / 10) * 10;
  const first = night.bins[0]?.x0 ?? 0;
  const at = (v: number) => (v - first) / binMs;
  const tickEvery = Math.max(1, Math.ceil(night.bins.length / 6));
  return (
    <>
      <ChartFrame
        title="Latency on the test split"
        subtitle={`Inference + decoding per frame, one thread on ${cpu}`}
        legend={<VariantLegend views={views} />}
        table={() => (
          <DataTable
            caption="Latency per variant"
            rows={rows}
            rowKey={(r) => r.key}
            columns={[
              { key: 'm', header: 'Latency', render: (r) => r.label },
              ...views.map((v, i) => ({
                key: v.variant,
                header: v.label,
                align: 'right' as const,
                render: (r: (typeof rows)[number]) => ms(r.values[i] ?? 0),
              })),
            ]}
          />
        )}
      >
        <HBarChart
          series={variantSeries(views)}
          rows={rows}
          domain={[0, top]}
          format={ms}
          formatTick={(v) => formatNumber(v, 0)}
          labelSeries={shipped}
          labelWidth={116}
          ticks={4}
          ariaLabel="Median and 95th percentile latency per variant, milliseconds"
        />
      </ChartFrame>
      <ChartFrame
        title="Latency, every frame of the night"
        subtitle={`${night.frames.toLocaleString('en-GB')} frames, ${views[shipped]?.label ?? ''}, ${binMs} ms bins`}
        note="Each frame's inference + decoding time as logged by the room-node code path during the night run."
        table={() => (
          <DataTable
            caption="Night latency histogram"
            rows={night.bins}
            rowKey={(b) => String(b.x0)}
            maxHeight={220}
            columns={[
              { key: 'b', header: 'Latency', render: (b) => `${b.x0}–${b.x1} ms` },
              { key: 'n', header: 'Frames', align: 'right', render: (b) => b.count },
            ]}
          />
        )}
      >
        <ColumnChart
          columns={night.bins.map((b) => ({
            key: String(b.x0),
            value: b.count,
            title: `${b.x0}–${b.x1} ms`,
          }))}
          seriesLabel="frames"
          format={(v) => formatNumber(v, 0)}
          xTicks={night.bins
            .filter((_, i) => i % tickEvery === 0)
            .map((b) => ({ at: at(b.x0), label: `${b.x0}` }))}
          references={[
            { key: 'p50', at: at(night.p50), label: `p50 ${formatNumber(night.p50, 0)} ms` },
            { key: 'p95', at: at(night.p95), label: `p95 ${formatNumber(night.p95, 0)} ms` },
          ]}
          height={170}
          ariaLabel="Histogram of per-frame latency over the night"
        />
      </ChartFrame>
    </>
  );
}
