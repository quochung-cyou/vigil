/**
 * The System page's panels beside the 3D stage, every figure from the QNX
 * evidence: the cross-OS checks; the inspector for what the pointer is on
 * (a process with its CPUs, schedule, measured CPU and memory, and the
 * per-call distribution of the recorded calls that reach it; a part with
 * its size and source); the message-passing round trip against payload;
 * the breadcrumb of the stage and the key to what the 3D shows.
 */
import { useMemo, useState } from 'react';
import { ChartFrame } from '@/charts/ChartFrame';
import { DataTable } from '@/charts/DataTable';
import { Legend } from '@/charts/Legend';
import { LineChart, type LineSeries } from '@/charts/LineChart';
import { seriesColor, type SeriesSlot } from '@/charts/series';
import {
  crossOsChecks,
  QEMU_TIMING_NOTE,
  rateKind,
  ROUND_TRIP_SCALE_US,
  type CheckStatus,
} from '@/data/qnx/qnxDerive';
import type { QnxEvidence, RunEvent, TimedLink } from '@/data/qnx/qnxEvidence';
import {
  benchLines,
  BINS_PER_DECADE,
  decadeRange,
  decadeTicks,
  eventPairs,
  laneAxis,
  logHistogram,
  type EventPair,
} from '@/data/system/systemCharts';
import { FOCUS, focusTrail, type FocusId } from '@/data/system/systemFocus';
import type { DeviceHardware, HardwareId, Part } from '@/data/system/systemHardware';
import { allParts } from '@/data/system/systemHardware';
import { STATE_TEXT } from '@/data/system/componentState';
import type { Flow, SocProcess, SystemModel } from '@/data/system/systemModel';
import { FAST_COLOR, SLOW_COLOR, TRAVEL_S } from '@/scene/system/anchors';
import { formatBytes, formatKiB, formatUs } from '@/scene/system/systemFormat';
import { useSystemView } from '@/scene/system/systemViewStore';
import { useElementSize } from '@/ui/hooks/useElementSize';
import { useTextWidth, type LabelFont } from '@/ui/hooks/useTextWidth';
import { Panel } from '@/ui/Panel';
import styles from './system.module.css';

const STATUS_TEXT: Record<CheckStatus, string> = {
  identical: 'Identical',
  differs: 'Differs',
};

export function CrossOsChecks({ evidence }: { evidence: QnxEvidence }) {
  return (
    <Panel title="Cross-OS checks">
      <ul className={styles.checks}>
        {crossOsChecks(evidence).map((c) => (
          <li key={c.id} className={styles.check}>
            <div className={styles.checkHead}>
              <span className={styles.checkTitle}>{c.title}</span>
              <span className={styles.status} data-status={c.status}>
                {STATUS_TEXT[c.status]}
              </span>
            </div>
            <span className={styles.compares}>{c.compares}</span>
            {c.facts.length ? (
              <dl className={styles.facts}>
                {c.facts.map((f) => (
                  <div key={f.label} style={{ display: 'contents' }}>
                    <dt>{f.label}</dt>
                    <dd>{f.value}</dd>
                  </div>
                ))}
              </dl>
            ) : null}
          </li>
        ))}
      </ul>
    </Panel>
  );
}

const pct = (v: number) => `${v.toFixed(v < 1 ? 2 : 1)} %`;

/** Both distributions of a link on one log range: round trip, then handler. */
function series0(link: TimedLink, range: [number, number]) {
  return [logHistogram(link.roundTripUs, range), logHistogram(link.handlerUs, range)] as const;
}

/** The per-call distribution of one recorded link: round trip and handler time, share of calls per bin. */
export function CallDistribution({ link }: { link: TimedLink }) {
  const range = useMemo(() => {
    const [a0, a1] = decadeRange(link.roundTripUs);
    const [b0, b1] = decadeRange(link.handlerUs);
    return [Math.min(a0, b0), Math.max(a1, b1)] as [number, number];
  }, [link]);
  const series = useMemo<LineSeries[]>(() => {
    const [rt, h] = series0(link, range);
    return [
      { id: 'rt', label: 'Round trip (gateway MsgSend → MsgReply)', slot: 1, points: rt, area: true },
      { id: 'h', label: 'Handler (inside the node)', slot: 2, points: h },
    ];
  }, [link, range]);
  const top = Math.max(1, ...series.flatMap((s) => s.points.map((p) => p.y)));
  const variant = link.request.split('::')[1] ?? link.request;
  return (
    <ChartFrame
      title={`${variant}: every recorded call`}
      subtitle={`${link.count.toLocaleString('en-GB')} calls, ${link.run}`}
      legend={<Legend items={series.map((s) => ({ label: s.label, color: seriesColor(s.slot), mark: 'line' as const }))} />}
      table={() => (
        <DataTable
          caption={`Share of ${link.request} calls per bin`}
          rowKey={(_, i) => String(i)}
          rows={(series[0]?.points ?? []).map((_, i) => i)}
          columns={[
            {
              key: 'from',
              header: 'From',
              render: (i) => formatUs(10 ** ((series[0]?.points[i]?.x ?? 0) - 0.5 / BINS_PER_DECADE)),
            },
            ...series.map((s) => ({
              key: s.id,
              header: s.label,
              align: 'right' as const,
              render: (i: number) => pct(s.points[i]?.y ?? 0),
            })),
          ]}
        />
      )}
      note={`Share of calls per tenth of a decade. ${QEMU_TIMING_NOTE}.`}
    >
      <LineChart
        series={series}
        xDomain={range}
        yDomain={[0, Math.ceil(top / 10) * 10]}
        height={150}
        xTicks={(d) => decadeTicks(d, formatUs)}
        formatX={(x) => formatUs(10 ** x)}
        formatY={pct}
        ariaLabel={`Distribution of the round trip and handler time of ${link.count} ${link.request} calls`}
      />
    </ChartFrame>
  );
}

/** Severity → status colour and mark height (px); the legend names each, so colour is never alone. */
const SEVERITY: Record<string, { color: string; h: number }> = {
  Info: { color: 'var(--status-neutral)', h: 9 },
  Alert: { color: 'var(--status-warning)', h: 15 },
  Alarm: { color: 'var(--status-critical)', h: 21 },
};
const severityOf = (s: string) => SEVERITY[s] ?? { color: 'var(--status-serious)', h: 15 };

const LANE_H = 92;
const LANE_LEFT = 74;
const LANE_Y = { linux: 30, qnx: 70 } as const;
/** The time axis's tick labels' type, as system.module.css .laneTick sets it: measured to space them. */
const LANE_TICK_FONT: LabelFont = { px: 10, weight: 400 };
/** The least gap between two tick labels, in px (as the perception charts' HBarChart). */
const LANE_TICK_GAP = 8;
/** Most intervals on the time axis. */
const LANE_TICKS = 6;

/**
 * The care events of the same night through the product on Linux (in-process) and as
 * QNX processes (events.json): one lane per OS, a mark per event by severity, a line
 * joining each pair. Identical runs draw straight joins; a lone mark is an event one
 * OS raised and the other did not.
 */
/** A recorded event by its kind, as the run recorded it ("RobotArrived"); its message is not shown. */
const kindLabel = (e: RunEvent | undefined): string => e?.kind ?? '';

export function EventLanes({ evidence }: { evidence: QnxEvidence }) {
  const { linux, qnx } = evidence.events;
  const pairs = useMemo(() => eventPairs(linux.events, qnx.events), [linux, qnx]);
  const [ref, { width }] = useElementSize<HTMLDivElement>();
  const [hover, setHover] = useState<number | null>(null);
  const tickWidth = useTextWidth(LANE_TICK_FONT);
  const axisPx = Math.max(1, width - LANE_LEFT - 22);
  // The run's own span, as many ticks as leave every label its width and a gap (#264, #266).
  const axis = laneAxis(evidence.events, axisPx, LANE_TICKS, (t) => tickWidth(`${t} s`) + LANE_TICK_GAP);
  const x = (t: number) => LANE_LEFT + axis.at(t);
  const matched = pairs.filter((p) => p.dtS !== null);
  const maxDt = Math.max(0, ...matched.map((p) => Math.abs(p.dtS ?? 0)));
  const hovered = hover !== null ? pairs[hover] : undefined;
  const ev = (p: EventPair | undefined): RunEvent | undefined =>
    p ? (p.linux !== null ? linux.events[p.linux] : p.qnx !== null ? qnx.events[p.qnx] : undefined) : undefined;
  const shown = ev(hovered);
  return (
    <ChartFrame
      title="Care events: Linux and QNX"
      subtitle={`${matched.length} of ${pairs.length} events in both lanes, largest time difference ${maxDt.toFixed(1)} s`}
      legend={
        <Legend
          items={Object.entries(SEVERITY).map(([label, s]) => ({ label, color: s.color, mark: 'rect' as const }))}
        />
      }
      table={() => (
        <DataTable
          caption="Care events of the open loop on Linux and on QNX"
          rowKey={(_, i) => String(i)}
          rows={pairs}
          columns={[
            { key: 'event', header: 'Event', render: (p) => kindLabel(ev(p)) },
            { key: 'linux', header: 'Linux t', align: 'right', render: (p) => (p.linux !== null ? `${linux.events[p.linux]?.t.toFixed(1)} s` : '—') },
            { key: 'qnx', header: 'QNX t', align: 'right', render: (p) => (p.qnx !== null ? `${qnx.events[p.qnx]?.t.toFixed(1)} s` : '—') },
          ]}
        />
      )}
      note={`The same recording, true states replayed (open loop): ${linux.os} vs ${qnx.os}. Times are each run's recording time.`}
    >
      <div ref={ref} className={styles.lanes}>
        {width > 0 ? (
          <svg width={width} height={LANE_H} role="img" aria-label="Care events per OS on the recording's time axis">
            {(['linux', 'qnx'] as const).map((k) => (
              <g key={k}>
                <text x={0} y={LANE_Y[k] + 4} className={styles.laneLabel}>
                  {k === 'linux' ? 'Linux' : 'QNX 8.0'}
                </text>
                <line x1={LANE_LEFT} x2={width - 22} y1={LANE_Y[k]} y2={LANE_Y[k]} className={styles.laneAxis} />
              </g>
            ))}
            {axis.ticks.map((t) => (
              <text key={t} x={x(t)} y={LANE_H - 2} textAnchor="middle" className={styles.laneTick}>
                {t} s
              </text>
            ))}
            {pairs.map((p, i) => {
              const a = p.linux !== null ? linux.events[p.linux] : undefined;
              const b = p.qnx !== null ? qnx.events[p.qnx] : undefined;
              const s = severityOf((a ?? b)?.severity ?? '');
              const on = hover === i;
              return (
                <g key={i} onMouseEnter={() => setHover(i)} onMouseLeave={() => setHover(null)}>
                  {a && b ? (
                    <line x1={x(a.t)} y1={LANE_Y.linux} x2={x(b.t)} y2={LANE_Y.qnx} stroke={s.color} strokeWidth={on ? 2 : 1} opacity={0.55} />
                  ) : null}
                  {a ? <rect x={x(a.t) - 1.5} y={LANE_Y.linux - s.h} width={3} height={s.h} rx={1.5} fill={s.color} /> : null}
                  {b ? <rect x={x(b.t) - 1.5} y={LANE_Y.qnx - s.h} width={3} height={s.h} rx={1.5} fill={s.color} /> : null}
                  {/* Hit target wider than the marks. */}
                  <rect x={x((a ?? b)?.t ?? 0) - 7} y={LANE_Y.linux - 22} width={14} height={LANE_Y.qnx - LANE_Y.linux + 24} fill="transparent" />
                </g>
              );
            })}
          </svg>
        ) : null}
        <p className={styles.laneReadout} aria-live="polite">
          {shown
            ? `${shown.t.toFixed(1)} s · ${kindLabel(shown)} · ${hovered?.dtS !== null && hovered?.dtS !== undefined ? `both OSes (Δ ${hovered.dtS.toFixed(1)} s)` : hovered?.linux !== null ? 'Linux only' : 'QNX only'}`
            : 'Point at an event.'}
        </p>
      </div>
    </ChartFrame>
  );
}

const BENCH_SLOTS: SeriesSlot[] = [1, 2, 3];

/** Round trip p50 against payload: one line per node. */
export function PayloadLatency({ evidence }: { evidence: QnxEvidence }) {
  const lines = useMemo(() => benchLines(evidence.summary.messagePassing), [evidence]);
  const series: LineSeries[] = lines.slice(0, 3).map((l, i) => ({
    id: l.node,
    label: l.node,
    slot: BENCH_SLOTS[i] as SeriesSlot,
    points: l.points,
    showPoints: true,
  }));
  const xs = lines[0]?.points.map((p) => p.x) ?? [];
  const n = evidence.summary.messagePassing[0]?.roundTrip.n ?? 0;
  return (
    <ChartFrame
      title="Message passing: payload against round trip"
      subtitle={`p50 of ${n} empty-handler MsgSend → MsgReply round trips per point, from the gateway`}
      legend={<Legend items={series.map((s) => ({ label: s.label, color: seriesColor(s.slot), mark: 'line' as const }))} />}
      table={() => (
        <DataTable
          caption="Round trip p50 by payload"
          rowKey={(l) => l.node}
          rows={lines}
          columns={[
            { key: 'node', header: 'Node', render: (l) => l.node },
            ...xs.map((x, i) => ({
              key: String(x),
              header: formatBytes(2 ** x),
              align: 'right' as const,
              render: (l: (typeof lines)[number]) => formatUs(l.points[i]?.y ?? 0),
            })),
          ]}
        />
      )}
      note={`${QEMU_TIMING_NOTE}.`}
    >
      <LineChart
        series={series}
        xDomain={[Math.min(...xs), Math.max(...xs)]}
        yDomain={[0, Math.ceil(Math.max(1, ...lines.flatMap((l) => l.points.map((p) => p.y))) / 500) * 500]}
        height={150}
        xTicks={() => xs.map((x) => ({ value: x, label: formatBytes(2 ** x) }))}
        formatX={(x) => formatBytes(2 ** Math.round(x))}
        formatY={(us) => (us >= 1000 ? `${(us / 1000).toFixed(1)} ms` : `${Math.round(us)} µs`)}
        ariaLabel="Round-trip p50 of QNX message passing against payload size, per node"
      />
    </ChartFrame>
  );
}

function ProcessFacts({ p }: { p: SocProcess }) {
  return (
    <dl className={styles.facts}>
      <dt>Runs on</dt>
      <dd>
        {p.computer === 'robot' ? 'Robot' : 'Room node'} · BCM2712
        {p.cpus ? ` · CPU ${p.cpus.join(', ')}` : ''}
        {p.schedule ? ` · ${p.schedule}` : ''}
        {p.critical ? ' · critical' : ''}
      </dd>
      <dt>Placement</dt>
      <dd>{p.source}</dd>
      <dt>Why</dt>
      <dd>{p.why}</dd>
      <dt>State</dt>
      <dd>
        {STATE_TEXT[p.state]}
        {p.crate ? ` · crate ${p.crate}` : ''}
      </dd>
      {p.hosts.length ? (
        <>
          <dt>Carries</dt>
          <dd>{p.hosts.map((h) => `${h.name}: ${STATE_TEXT[h.state].toLowerCase()}`).join('; ')}</dd>
        </>
      ) : null}
      {p.state === 'qnx' ? (
        <>
          <dt>CPU peak</dt>
          <dd>{p.cpuPeakPct} % of one emulated CPU (hogs)</dd>
          <dt>Memory</dt>
          <dd>{p.memoryK !== null ? formatKiB(p.memoryK) : '—'} (hogs peak)</dd>
          {p.handler ? (
            <>
              <dt>Handler</dt>
              <dd>
                p50 {formatUs(p.handler.p50Us)} · p99 {formatUs(p.handler.p99Us)}
              </dd>
            </>
          ) : null}
          {p.roundTrip ? (
            <>
              <dt>Round trip</dt>
              <dd>
                p50 {formatUs(p.roundTrip.p50Us)} · p99 {formatUs(p.roundTrip.p99Us)}
              </dd>
            </>
          ) : null}
          <dt>Evidence</dt>
          <dd>Measured on QNX 8.0 in {QEMU_TIMING_NOTE}</dd>
        </>
      ) : null}
    </dl>
  );
}

function FlowFacts({ flow, evidence }: { flow: Flow; evidence: QnxEvidence }) {
  const link = flow.timed !== null ? evidence.calls.links[flow.timed] : undefined;
  return (
    <>
      <dl className={styles.facts}>
        <dt>Path</dt>
        <dd>{flow.legs.map((l) => `${l.medium}${l.inRun ? '' : ' [product path]'}`).join(' → ')}</dd>
        {link ? (
          <>
            <dt>Calls</dt>
            <dd>
              {link.count.toLocaleString('en-GB')} at {link.ratePerS.toFixed(0)}/s {rateKind(evidence)} (
              {link.rateSource})
            </dd>
          </>
        ) : null}
      </dl>
      <p className={styles.caption}>{flow.note}</p>
      {link ? <CallDistribution link={link} /> : null}
    </>
  );
}

function PartFacts({ part }: { part: Part }) {
  const mm = (v: number) => (v * 1000).toFixed(v * 1000 < 10 ? 2 : 1);
  return (
    <dl className={styles.facts}>
      <dt>Size</dt>
      <dd>
        {mm(part.size[0])} × {mm(part.size[1])} × {mm(part.size[2])} mm
      </dd>
      <dt>Source</dt>
      <dd>
        {part.source.tag === 'Design' ? '[D] ' : part.source.tag === 'Allocation' ? 'Allocation: ' : ''}
        {part.source.ref}
      </dd>
      <dt>Model</dt>
      <dd>
        Hardware CAD node {part.cad.node} in {part.cad.device}.glb (tools/cad from vigil-hw; the same model the
        Hardware page draws)
      </dd>
    </dl>
  );
}

export interface InspectorProps {
  evidence: QnxEvidence;
  model: SystemModel;
  hardware: Record<HardwareId, DeviceHardware>;
}

/** What the pointer is on (or was last on): a process, a part, or a component no process carries. */
export function Inspector({ evidence, model, hardware }: InspectorProps) {
  const inspected = useSystemView((s) => s.inspected);
  const fallback = model.flows.find((f) => f.timed !== null)?.to ?? null;
  const id = inspected ?? (fallback ? `process:room-node:${fallback}` : null);
  const [kind, a, b] = (id ?? '').split(':');
  if (kind === 'process' && a && b) {
    const p = model.processes.find((x) => x.computer === a && x.id === b);
    if (!p) return null;
    const flows = model.flows.filter((f) => f.to === p.id);
    return (
      <Panel title={p.name === p.id ? p.name : `${p.name} · ${p.id}`}>
        <ProcessFacts p={p} />
        {flows.map((f) => (
          <FlowFacts key={f.id} flow={f} evidence={evidence} />
        ))}
      </Panel>
    );
  }
  if (kind === 'part' && a && b) {
    const part = allParts(hardware[a as HardwareId]?.parts ?? []).find((x) => x.id === b);
    if (!part) return null;
    return (
      <Panel title={part.label}>
        <PartFacts part={part} />
      </Panel>
    );
  }
  if (kind === 'planned' && a && b) {
    const u = model.unhosted.find((x) => x.computer === a && x.name === b);
    if (!u) return null;
    return (
      <Panel title={u.name}>
        <dl className={styles.facts}>
          <dt>State</dt>
          <dd>{STATE_TEXT[u.state]}</dd>
          <dt>Device spec</dt>
          <dd>{u.purpose}</dd>
          <dt>Drawn</dt>
          <dd>As an outline above the {u.computer === 'robot' ? "robot's" : "room node's"} SoC</dd>
        </dl>
      </Panel>
    );
  }
  return null;
}

/** Where the stage is: apartment › device › board › chip, each a step back up. */
export function StageTrail() {
  const focus = useSystemView((s) => s.focus);
  const setFocus = useSystemView((s) => s.setFocus);
  const trail = focusTrail(focus);
  return (
    <nav className={styles.trail} aria-label="Stage level">
      {trail.map((f: FocusId, i) => (
        <span key={f} className={styles.trailStep}>
          {i > 0 ? <span aria-hidden> › </span> : null}
          {i < trail.length - 1 ? (
            <button type="button" className={styles.trailButton} onClick={() => setFocus(f)}>
              {FOCUS[f].label}
            </button>
          ) : (
            <span aria-current="location">{FOCUS[f].label}</span>
          )}
        </span>
      ))}
    </nav>
  );
}

/** What the shapes and the moving lights are; the light's colour is that call's measured round trip. */
export function SystemKey({ evidence, statusChecked }: { evidence: QnxEvidence; statusChecked: boolean }) {
  const [lo, hi] = ROUND_TRIP_SCALE_US;
  const care = evidence.summary.qnx.timing.care_ipc;
  return (
    <div className={styles.key} aria-label="Legend">
      <span className={styles.keyItem}>
        <span className={styles.swatch} data-shape="square" aria-hidden />
        Ran on QNX 8.0 (QEMU): footprint = memory, height = CPU share
      </span>
      <span className={styles.keyItem}>
        <span className={styles.swatch} data-shape="ring" aria-hidden />
        Bright outline: runs on Linux · faint: in design
      </span>
      <span className={styles.keyItem}>
        One light = one recorded call, its round trip
        <span
          className={styles.ramp}
          style={{ background: `linear-gradient(90deg, ${FAST_COLOR}, ${SLOW_COLOR})` }}
          aria-hidden
        />
        {formatUs(lo)} → {formatUs(hi)}
      </span>
      <span className={styles.keyNote}>
        Calls leave at their link&apos;s scheduled rate in recorded order. Each takes {TRAVEL_S} s over
        its whole path, slowed to be seen: the measured care round trip p50 is{' '}
        {care ? formatUs(care.p50Us) : '—'}, the hop on the chip; cables, traces and Wi-Fi show the
        product&apos;s path. {QEMU_TIMING_NOTE}. Chips at their datasheet or drawing size; the core tiles
        are a logical floorplan [D].
        {statusChecked
          ? ''
          : ' This build could not read the README status table, so nothing outside the QNX run shows as built.'}
      </span>
    </div>
  );
}
