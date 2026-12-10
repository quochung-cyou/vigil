/**
 * Controls and readout for the hardware's inside: which device, which
 * layers, the bus key (colour and rated rate of every bus drawn), and the
 * part under the cursor with where its numbers come from.
 */
import type { AsmCable, AsmPart, DeviceAssembly } from '@/data/contract';
import { shownDesignText } from '@/dashboard/hardware/designText';
import { lineLabel, lineTitle } from '@/data/hardware/assembly';
import { assetUrl } from '@/data/config';
import { cadPath, supplyLabel, type CadDevice, type CadManifest } from '@/data/hardware/cad';
import type { AssemblyShow } from '@/scene/hardware/AssemblyLayer';
import { Panel } from '@/ui/Panel';
import { SegmentedControl } from '@/ui/SegmentedControl';
import { DEVICE_OPTIONS, type DeviceId } from './deviceOptions';
import styles from './InsidePanel.module.css';

export type { DeviceId };

export interface InsideView extends AssemblyShow {
  cutaway: boolean;
}

export interface InsidePanelProps {
  device: DeviceAssembly;
  /** The device's CAD: supply, print checks and the STEP/STL of every part. */
  cad: CadDevice;
  /** How the device's printed parts print, as design facts (one line per part). */
  printNotes: CadManifest['printNotes'];
  deviceId: DeviceId;
  onDevice: (d: DeviceId) => void;
  view: InsideView;
  onView: (v: InsideView) => void;
  hovered: AsmPart | null;
  /** The cable under the pointer: its section, bend, cut length and plugs. */
  hoveredCable: AsmCable | null;
}

const mm = (m: number, digits = 0) => `${(m * 1000).toFixed(digits)} mm`;

function sectionLabel(c: AsmCable): string {
  return c.section.type === 'round'
    ? `Ø${(c.section.diameterM * 1000).toFixed(1)} mm`
    : `${(c.section.widthM * 1000).toFixed(0)} × ${(c.section.thicknessM * 1000).toFixed(1)} mm flat`;
}

function CableCard({ c }: { c: AsmCable }) {
  const tight = c.tightestBendM < c.minBendM - 1e-6;
  return (
    <div className={styles.card} aria-live="polite">
      <div className={styles.cardHead}>
        <strong>{shownDesignText(c.bus)}</strong>
        <i className={styles.swatch} style={{ background: c.colour }} />
      </div>
      <ul className={styles.dims}>
        <li title={lineTitle(c)}>
          <span>
            {c.from.part} → {c.to.part}
          </span>
          <span className={styles.value}>{lineLabel(c)}</span>
        </li>
        {c.signal ? (
          <li className={styles.signal} title={c.signal.source}>
            {c.signal.detail}
          </li>
        ) : null}
        <li title={c.sectionSource}>
          <span>
            {c.conductors} × {c.gaugeAwg !== null ? `${c.gaugeAwg} AWG` : 'conductors'}
          </span>
          <span className={styles.value}>{sectionLabel(c)}</span>
        </li>
        <li title={c.bendSource}>
          <span>bend, tightest / minimum</span>
          <span className={styles.value} data-tight={tight ? 'true' : undefined}>
            {mm(c.tightestBendM, 1)} / {mm(c.minBendM, 1)}
          </span>
        </li>
        <li title={c.bomSource}>
          <span>routed · cut length</span>
          <span className={styles.value}>
            {mm(c.lengthM)} · {mm(c.bomLengthM)}
          </span>
        </li>
        {[c.from, c.to].map((e, k) => (
          <li key={k} title={e.plug.source}>
            <span>
              {e.part} · {e.connector}
            </span>
            <span className={styles.value}>
              {e.plug.kind}
              {e.plug.afterRouting ? ' (crimped after routing)' : ''}
            </span>
          </li>
        ))}
      </ul>
    </div>
  );
}

function harnessSummary(device: DeviceAssembly): string {
  const cut = device.cables.reduce((s, c) => s + c.bomLengthM, 0);
  const parts = [`${device.cables.length} cables`, `${cut.toFixed(1)} m to cut`];
  if (device.clips.length) parts.push(`${device.clips.length} clips`);
  if (device.grommets.length) parts.push(`${device.grommets.length} grommets`);
  return parts.join(' · ');
}

const LAYERS: { key: keyof InsideView; label: string }[] = [
  { key: 'parts', label: 'Parts' },
  { key: 'wiring', label: 'Wiring' },
  { key: 'flow', label: 'Flow' },
  { key: 'fields', label: 'Fields' },
  { key: 'cutaway', label: 'Cutaway' },
];

const TAG_LABEL: Record<AsmPart['tag'], string> = {
  Datasheet: 'datasheet',
  Design: 'design',
  Allocation: 'budget',
  Computed: 'computed',
  MeasuredSim: 'measured',
};

function busKey(device: DeviceAssembly) {
  const seen = new Map<string, { colour: string; rate: string; kind: string; title: string }>();
  for (const c of device.cables) {
    const name = c.bus.replace(/\s*\(.*\)$/, '');
    if (seen.has(name)) continue;
    seen.set(name, { colour: c.colour, rate: lineLabel(c), kind: c.kind, title: lineTitle(c) });
  }
  return [...seen.entries()];
}

const kb = (bytes: number) => `${Math.max(1, Math.round(bytes / 1000))} kB`;

export function InsidePanel(p: InsidePanelProps) {
  const cables = p.hovered
    ? p.device.cables.filter((c) => c.from.part === p.hovered?.id || c.to.part === p.hovered?.id)
    : [];
  const cadPart = p.hovered ? p.cad.parts[p.hovered.id] : undefined;
  const printNote = p.hovered
    ? p.printNotes.find((n) => n.part === p.hovered?.id)?.text
    : undefined;
  return (
    <Panel
      title="Inside"
      aside={
        <span className={styles.count}>
          {p.device.parts.length} parts · {p.device.cables.length} cables
        </span>
      }
    >
      <SegmentedControl<DeviceId>
        size="sm"
        label="Device"
        value={p.deviceId}
        onChange={p.onDevice}
        options={DEVICE_OPTIONS}
      />
      <div className={styles.layers} role="group" aria-label="Layers">
        {LAYERS.map((l) => (
          <button
            key={l.key}
            type="button"
            className={styles.layer}
            aria-pressed={p.view[l.key]}
            onClick={() => p.onView({ ...p.view, [l.key]: !p.view[l.key] })}
          >
            {l.label}
          </button>
        ))}
      </div>
      {p.hovered ? (
        <div className={styles.card} aria-live="polite">
          <div className={styles.cardHead}>
            <strong>{p.hovered.label}</strong>
            <span className={styles.tag} data-tag={p.hovered.tag}>
              {TAG_LABEL[p.hovered.tag]}
            </span>
          </div>
          {cadPart ? (
            <div className={styles.cad}>
              <span>
                {supplyLabel(cadPart.supply)}
                {p.hovered.massKg !== null ? ` · ${p.hovered.massKg.toFixed(2)} kg` : ''}
              </span>
              {cadPart.print ? (
                <span>
                  {cadPart.print.profile} ·{' '}
                  {printNote ??
                    (cadPart.print.fitsBed ? 'one print' : `${cadPart.print.segments} segments`)}
                </span>
              ) : null}
              <span className={styles.files}>
                <a href={assetUrl(cadPath(cadPart.step.file))} download>
                  STEP {kb(cadPart.step.bytes)}
                </a>
                {cadPart.stl ? (
                  <>
                    {' · '}
                    <a href={assetUrl(cadPath(cadPart.stl.file))} download>
                      STL {kb(cadPart.stl.bytes)}
                    </a>
                  </>
                ) : null}
              </span>
            </div>
          ) : null}
          <ul className={styles.dims}>
            {p.hovered.dims.slice(0, 3).map((d) => (
              <li key={d.quantity} title={shownDesignText(d.source) || undefined}>
                <span>{d.quantity}</span>
                <span className={styles.value}>
                  {d.valueMm > 0 ? `${d.valueMm.toFixed(1)} mm` : '—'}
                </span>
              </li>
            ))}
          </ul>
          {cables.slice(0, 4).map((c) => (
            <div key={c.id} className={styles.cable} title={lineTitle(c)}>
              <i style={{ background: c.colour }} />
              <span>{shownDesignText(c.bus)}</span>
              <span className={styles.value}>
                {lineLabel(c)} · {sectionLabel(c)} · cut {mm(c.bomLengthM)}
              </span>
            </div>
          ))}
        </div>
      ) : p.hoveredCable ? (
        <CableCard c={p.hoveredCable} />
      ) : (
        <div className={styles.key}>
          <p className={styles.harness}>Harness: {harnessSummary(p.device)}</p>
          {busKey(p.device).map(([name, b]) => (
            <div key={name} className={styles.keyRow} title={b.title}>
              <i style={{ background: b.colour }} data-kind={b.kind} />
              <span>{name}</span>
              <span className={styles.value}>{b.rate}</span>
            </div>
          ))}
        </div>
      )}
    </Panel>
  );
}
