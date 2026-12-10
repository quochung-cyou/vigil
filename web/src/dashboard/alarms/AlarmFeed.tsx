import { useMemo, useState } from 'react';
import type { CareEvent } from '@/data/contract';
import { useFeedStore } from '@/data/store/feedStore';
import { usePlaybackTime } from '@/data/store/hooks';
import { usePlaybackStore } from '@/data/store/playbackStore';
import { SegmentedControl } from '@/ui/SegmentedControl';
import { ALARM_FILTER_LABEL, eventKey, feedEvents, type AlarmFilter } from './alarmFilters';
import { AlarmItem } from './AlarmItem';
import { useFalseAlertOf } from './falseAlertMarks';
import styles from './AlarmFeed.module.css';

export interface AlarmFeedProps {
  /** Only this resident's events (null/undefined: everyone). */
  residentId?: string | null;
  /** Dense rows without the message line, for side panels. */
  compact?: boolean;
  /** Show at most this many rows. */
  limit?: number;
  initialFilter?: AlarmFilter;
  /** Hide the filter row (e.g. when space is very tight). */
  filterable?: boolean;
}

const FILTERS = (['all', 'raised', 'response'] as const).map((value) => ({
  value,
  label: ALARM_FILTER_LABEL[value],
}));

/** Events up to the playback time, newest first. Clicking an event seeks playback to it. */
export function AlarmFeed({
  residentId,
  compact,
  limit,
  initialFilter = 'all',
  filterable = true,
}: AlarmFeedProps) {
  const [filter, setFilter] = useState<AlarmFilter>(initialFilter);
  const events = useFeedStore((s) => s.events);
  const start = useFeedStore((s) => s.world?.meta.startClockS ?? 0);
  const falseAlertOf = useFalseAlertOf(useFeedStore((s) => s.world?.meta.id ?? null));
  const t = usePlaybackTime(0.5);
  const rows = useMemo(
    () => feedEvents(events, { t, filter, residentId: residentId ?? null, limit }),
    [events, t, filter, residentId, limit],
  );
  const select = (event: CareEvent) => usePlaybackStore.getState().seek(event.t);

  return (
    <div className={styles.feed}>
      {filterable ? (
        <SegmentedControl<AlarmFilter>
          size="sm"
          label="Show events"
          options={FILTERS}
          value={filter}
          onChange={setFilter}
        />
      ) : null}
      {rows.length === 0 ? (
        <p className={styles.empty}>Nothing yet</p>
      ) : (
        <ol className={styles.list} aria-live="polite">
          {rows.map((event, i) => (
            <AlarmItem
              key={eventKey(event, i)}
              event={event}
              startClockS={start}
              now={t}
              compact={compact}
              onSelect={select}
              falseAlert={falseAlertOf(event)}
            />
          ))}
        </ol>
      )}
    </div>
  );
}
