import type { CareEvent } from '@/data/contract';
import { formatAgo, formatRecordingClock } from '@/lib/format';
import { StatusIcon } from '@/ui/icons/StatusIcon';
import { STATUS_LABEL } from '@/ui/status';
import { TipBubble } from '@/ui/TipBubble';
import { shownMessage } from './eventMessage';
import type { FalseAlertMark } from './falseAlertMarks';
import { EVENT_KIND_LABEL, eventTone, sourceLabel } from './severity';
import styles from './AlarmItem.module.css';

export interface AlarmItemProps {
  event: CareEvent;
  /** Wall-clock time of t = 0 (RecordingMeta.startClockS). */
  startClockS: number;
  /** Current playback time, for "x min ago". */
  now: number;
  compact?: boolean;
  onSelect?: (event: CareEvent) => void;
  /** Where it happened, shown before the kind (e.g. "Room 3" in the ward feed). */
  context?: string;
  /** The night's scoring found this alert false (simulation lens): shown under the kind, compact or not. */
  falseAlert: FalseAlertMark | null;
}

/** One event: shape-coded status icon, kind label, message, time. Click to jump there. */
export function AlarmItem({
  event,
  startClockS,
  now,
  compact,
  onSelect,
  context,
  falseAlert,
}: AlarmItemProps) {
  const tone = eventTone(event);
  return (
    <li className={`${styles.item} ${compact ? styles.compact : ''}`} data-tone={tone}>
      <button
        type="button"
        className={styles.button}
        onClick={() => onSelect?.(event)}
        title={`${shownMessage(event.message)} (${sourceLabel(event.source)})`}
      >
        <span className={styles.icon}>
          <StatusIcon tone={tone} size={compact ? 14 : 16} title={STATUS_LABEL[tone]} />
        </span>
        <span className={styles.body}>
          <span className={styles.kind}>
            {context ? <span className={styles.context}>{context}</span> : null}
            {EVENT_KIND_LABEL[event.kind]}
          </span>
          {falseAlert ? (
            // The row is a button, focusable already: it shows the reason on focus (AlarmItem.module.css).
            <TipBubble
              tip={falseAlert.reason}
              className={styles.falseAlert}
              focusable={false}
              above
            >
              {falseAlert.mark}
            </TipBubble>
          ) : null}
          {compact ? null : <span className={styles.message}>{shownMessage(event.message)}</span>}
        </span>
        <span className={styles.when}>
          <span className={styles.clock}>{formatRecordingClock(startClockS, event.t)}</span>
          <span className={styles.ago}>{formatAgo(event.t, now)}</span>
        </span>
      </button>
    </li>
  );
}
