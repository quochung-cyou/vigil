import { useMemo } from 'react';
import { ChartFrame } from '@/charts/ChartFrame';
import { useDetectedSegments, useTruthSegments } from '@/data/store/derivedHooks';
import { useFeedStore } from '@/data/store/feedStore';
import { usePlaybackTime } from '@/data/store/hooks';
import { usePlaybackStore } from '@/data/store/playbackStore';
import { useFalseAlertOf } from '@/dashboard/alarms/falseAlertMarks';
import { markerEvents, tonesPresent } from './ribbon';
import { StateTimelineTable } from './StateTimelineTable';
import { TimelinePlot, type TimelineRow } from './TimelinePlot';
import { ToneLegend } from './ToneLegend';

export interface StateTimelineProps {
  residentId: string;
  title?: string;
}

/**
 * The night as state ribbons: what the system detected above what the
 * simulator knows to be true, with raised events marked on top.
 */
export function StateTimeline({ residentId, title = 'Night states' }: StateTimelineProps) {
  const detected = useDetectedSegments(residentId);
  const truth = useTruthSegments(residentId);
  const events = useFeedStore((s) => s.events);
  const range = useFeedStore((s) => s.range);
  const start = useFeedStore((s) => s.world?.meta.startClockS ?? 0);
  const falseAlertOf = useFalseAlertOf(useFeedStore((s) => s.world?.meta.id ?? null));
  const now = usePlaybackTime(0.25);
  const rows = useMemo<TimelineRow[]>(
    () => [
      { id: 'detected', label: 'Detected', segments: detected },
      { id: 'truth', label: 'Truth', segments: truth },
    ],
    [detected, truth],
  );
  const markers = useMemo(() => markerEvents(events, residentId), [events, residentId]);
  const tones = useMemo(() => tonesPresent([...detected, ...truth]), [detected, truth]);
  const seek = (t: number) => usePlaybackStore.getState().seek(t);

  return (
    <ChartFrame
      title={title}
      legend={<ToneLegend tones={tones} />}
      table={() => <StateTimelineTable rows={rows} startClockS={start} />}
    >
      <TimelinePlot
        rows={rows}
        markers={markers}
        falseAlertOf={falseAlertOf}
        range={range}
        startClockS={start}
        now={now}
        onSeek={seek}
      />
    </ChartFrame>
  );
}
