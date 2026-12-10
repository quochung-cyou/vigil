import { useEffect } from 'react';
import { usePlaybackTime } from '@/data/store/hooks';
import { usePlaybackStore } from '@/data/store/playbackStore';
import { activeTimeline, useTimelineStore } from '@/data/store/timelineStore';
import { PLAYBACK_SPEEDS, type PlaybackSpeed } from '@/data/timeline/clock';
import { formatRecordingClock } from '@/lib/format';
import { IconButton } from '@/ui/IconButton';
import { SegmentedControl } from '@/ui/SegmentedControl';
import { Scrubber } from './Scrubber';
import styles from './PlaybackBar.module.css';

const SPEED_OPTIONS = PLAYBACK_SPEEDS.map((s) => ({
  value: s,
  label: `${s}×`,
  ariaLabel: `${s} times speed`,
}));

function isTyping(target: EventTarget | null): boolean {
  return (
    target instanceof HTMLElement &&
    (target.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(target.tagName))
  );
}

/** Space toggles playback, arrow keys step 5 s (shift: 30 s). */
function usePlaybackKeys(): void {
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (isTyping(e.target) || e.metaKey || e.ctrlKey || e.altKey) return;
      const s = usePlaybackStore.getState();
      if (e.key === ' ') {
        e.preventDefault();
        s.toggle();
      } else if (e.key === 'ArrowRight' || e.key === 'ArrowLeft') {
        const step = (e.shiftKey ? 30 : 5) * (e.key === 'ArrowRight' ? 1 : -1);
        s.seekBy(step);
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, []);
}

/** Shared playback controls: play/pause, speed, loop, scrubber with event ticks and the wall clock. */
export function PlaybackBar() {
  const playing = usePlaybackStore((s) => s.playing);
  const speed = usePlaybackStore((s) => s.speed);
  const loop = usePlaybackStore((s) => s.loop);
  const range = usePlaybackStore((s) => s.range);
  const { toggle, setSpeed, setLoop, seekBy } = usePlaybackStore.getState();
  const start = useTimelineStore((s) => activeTimeline(s).startClockS);
  const t = usePlaybackTime(1);
  usePlaybackKeys();

  if (start === null) return null;
  return (
    <div className={styles.bar} role="group" aria-label="Playback">
      <div className={styles.controls}>
        <IconButton icon="back" label="Back 30 s" size="sm" onClick={() => seekBy(-30)} />
        <IconButton
          icon={playing ? 'pause' : 'play'}
          label={playing ? 'Pause (space)' : 'Play (space)'}
          size="lg"
          variant="solid"
          onClick={toggle}
        />
        <IconButton icon="forward" label="Forward 30 s" size="sm" onClick={() => seekBy(30)} />
      </div>
      <span className={styles.time}>{formatRecordingClock(start, t)}</span>
      <Scrubber />
      <span className={styles.time} data-muted>
        {formatRecordingClock(start, range.end)}
      </span>
      <div className={styles.rate}>
        <SegmentedControl<PlaybackSpeed>
          size="sm"
          label="Playback speed"
          options={SPEED_OPTIONS}
          value={speed}
          onChange={setSpeed}
        />
        <IconButton
          icon="loop"
          label={loop ? 'Loop on' : 'Loop off'}
          pressed={loop}
          size="sm"
          onClick={() => setLoop(!loop)}
        />
      </div>
    </div>
  );
}
