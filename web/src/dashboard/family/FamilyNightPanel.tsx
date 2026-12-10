/**
 * The resident's night for relatives, as one ribbon (visual audit item 13):
 * the night from its start to its end in the Day page's colours, pins where
 * a carer came, where the robot helped and where a fall began, and the
 * night's few numbers as one compact row under it.
 */
import { useMemo } from 'react';
import type { DayRecording, ResidentDay } from '@/data/contract';
import { formatClock } from '@/lib/format';
import { Icon } from '@/ui/icons/Icon';
import type { IconName } from '@/ui/icons/glyphs';
import { StaffTimingNote } from '@/dashboard/staff/StaffTimingNote';
import { ACTIVITY_COLOR } from '@/scene/day/dayPalette';
import { ACTIVITY_LABEL } from '@/scene/day/ringModel';
import type { FamilySummary } from './familySummary';
import { familyTiles } from './familyTiles';
import { drawnShare, nightRibbon, type RibbonPinKind } from './nightRibbon';
import styles from './FamilyNightPanel.module.css';

const PIN_ICON: Record<RibbonPinKind, IconName> = { visit: 'heart', robot: 'robot', fall: 'bell' };
const PIN_LABEL: Record<RibbonPinKind, string> = {
  visit: 'A carer came',
  robot: 'The robot helped',
  fall: 'A fall',
};

export interface FamilyNightPanelProps {
  day: DayRecording;
  resident: ResidentDay;
  summary: FamilySummary;
}

export function FamilyNightPanel({ day, resident, summary }: FamilyNightPanelProps) {
  const ribbon = useMemo(() => nightRibbon(day, resident), [day, resident]);
  const stats = useMemo(() => familyTiles(summary), [summary]);
  const pct = (x: number) => `${(x * 100).toFixed(3)}%`;
  return (
    <section className={styles.panel} aria-label="Last night">
      <div className={styles.ribbonWrap}>
        <div className={styles.pins} aria-hidden>
          {ribbon.pins.map((p) => (
            <span
              key={`${p.kind}-${p.clockS}`}
              className={styles.pin}
              data-kind={p.kind}
              style={{ left: pct(p.at) }}
              title={`${PIN_LABEL[p.kind]} · ${formatClock(p.clockS, false)}`}
            >
              <Icon name={PIN_ICON[p.kind]} size={13} />
            </span>
          ))}
        </div>
        <div className={styles.ribbon} role="img" aria-label="The night, hour by hour">
          {ribbon.pieces.map((p) => {
            const shown = drawnShare(p);
            return (
              <span
                key={`${p.activity}-${p.from}`}
                className={styles.piece}
                data-activity={p.activity}
                style={{
                  left: pct(shown.from),
                  width: pct(shown.to - shown.from),
                  background: ACTIVITY_COLOR[p.activity],
                }}
                title={ACTIVITY_LABEL[p.activity]}
              />
            );
          })}
        </div>
        <div className={styles.ends}>
          <span>{formatClock(ribbon.startS, false)}</span>
          <span>{formatClock(ribbon.endS, false)}</span>
        </div>
      </div>
      <ul className={styles.stats}>
        {stats.map((s) => (
          <li key={s.id} title={s.hint}>
            <span className={styles.value}>
              {s.value}
              {s.unit ? <span className={styles.unit}>{s.unit}</span> : null}
            </span>
            <span className={styles.label}>{s.label}</span>
            {s.staffTiming ? <StaffTimingNote /> : null}
          </li>
        ))}
      </ul>
    </section>
  );
}
