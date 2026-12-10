import { useId, useMemo, useState, type PointerEvent } from 'react';
import { usePlaybackStore } from '@/data/store/playbackStore';
import { activeTimeline, useTimelineStore } from '@/data/store/timelineStore';
import { formatRecordingClock } from '@/lib/format';
import { useElementSize } from '@/ui/hooks/useElementSize';
import { TipBubble } from '@/ui/TipBubble';
import { useFalseAlertOf } from '@/dashboard/alarms/falseAlertMarks';
import { buildTicks, drawnTicks, falseTickNear, type Tick } from './scrubberTicks';
import styles from './PlaybackBar.module.css';

/**
 * One tick on the track. A false alert's tick is hollow (its colour is the
 * outline, PlaybackBar.module.css) and anchors the bubble with its text; the
 * bar opens it (`open`), since the tick gets no hover of its own. Other ticks
 * keep their text as a title.
 */
export function ScrubberTick({
  tick,
  open,
  bubbleId,
}: {
  tick: Tick;
  open: boolean;
  bubbleId: string;
}) {
  return (
    <span
      className={styles.tick}
      data-major={tick.major || undefined}
      data-false-alert={tick.falseAlert || undefined}
      style={{
        left: `${tick.left}%`,
        ...(tick.falseAlert ? { color: tick.color } : { background: tick.color }),
      }}
      title={tick.falseAlert ? undefined : tick.title}
    >
      {tick.falseAlert ? (
        <TipBubble
          tip={tick.title}
          focusable={false}
          above
          anchor="point"
          open={open}
          id={bubbleId}
        >
          {null}
        </TipBubble>
      ) : null}
    </span>
  );
}

/**
 * Timeline scrubber: a native range input over a track with event ticks. The
 * input lies over the whole track, so a tick gets no hover of its own. A
 * false alert's reason opens in a bubble above its tick while the pointer over
 * the input is on the tick, or while the focused input's thumb is (a keyboard
 * user stepping onto it). The input only reports where the pointer is: its
 * clicks and drags are unchanged.
 */
export function Scrubber() {
  const range = usePlaybackStore((s) => s.range);
  const t = usePlaybackStore((s) => s.t);
  const seek = usePlaybackStore((s) => s.seek);
  const events = useTimelineStore((s) => activeTimeline(s).events);
  const clock = useTimelineStore((s) => activeTimeline(s).startClockS ?? 0);
  const falseAlertOf = useFalseAlertOf(useTimelineStore((s) => activeTimeline(s).recordingId));
  const [ref, { width }] = useElementSize<HTMLDivElement>();
  const ticks = useMemo(
    () => drawnTicks(buildTicks(events, range.start, range.end, clock, falseAlertOf), width),
    [events, range, clock, falseAlertOf, width],
  );
  const [pointed, setPointed] = useState<string | null>(null);
  const [focused, setFocused] = useState(false);
  const bubbleId = useId();
  const span = range.end - range.start;
  const progress = span > 0 ? ((t - range.start) / span) * 100 : 0;
  const atThumb =
    focused && span > 0 ? falseTickNear(ticks, (t - range.start) / span, width) : null;
  // The pointer's tick first, else the thumb's; -1 when neither is on a false tick.
  const open = ticks.findIndex((k) => k.key === (pointed ?? atThumb?.key));

  const point = (e: PointerEvent<HTMLInputElement>) => {
    const box = e.currentTarget.getBoundingClientRect();
    const near =
      box.width > 0 ? falseTickNear(ticks, (e.clientX - box.left) / box.width, box.width) : null;
    setPointed(near?.key ?? null);
  };

  return (
    <div ref={ref} className={styles.scrubber}>
      <div className={styles.track} aria-hidden>
        <div className={styles.fill} style={{ width: `${progress}%` }} />
        {ticks.map((tick, i) => (
          <ScrubberTick
            key={tick.key}
            tick={tick}
            open={i === open}
            bubbleId={`${bubbleId}-${i}`}
          />
        ))}
      </div>
      <input
        className={styles.range}
        type="range"
        min={range.start}
        max={range.end}
        step={0.1}
        value={t}
        onChange={(e) => seek(Number(e.currentTarget.value))}
        onPointerMove={point}
        onPointerLeave={() => setPointed(null)}
        onFocus={() => setFocused(true)}
        onBlur={() => setFocused(false)}
        aria-label="Playback position"
        aria-valuetext={formatRecordingClock(clock, t)}
        aria-describedby={open < 0 ? undefined : `${bubbleId}-${open}`}
        disabled={span <= 0}
      />
    </div>
  );
}
