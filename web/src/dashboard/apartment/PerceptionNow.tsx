/**
 * One row under the resident's state: what the camera model decided at this
 * moment (the state handed to the care engine, with its confidence) beside
 * the simulator's truth, which is used only to score. Re-renders when the
 * 5 Hz perception frame changes, not every animation frame.
 */
import type { PersonState } from '@/data/contract';
import { frameIndexAtOrBefore } from '@/data/perception/frameLookup';
import { useWorldPerception } from '@/data/perception/stores';
import { usePlaybackStore } from '@/data/store/playbackStore';
import { STATE_TEXT } from '@/dashboard/state/stateText';
import { StatusIcon } from '@/ui/icons/StatusIcon';
import styles from './PerceptionNow.module.css';

function label(state: PersonState | null): string {
  return state ? STATE_TEXT[state].label : '—';
}

export function PerceptionNow() {
  const { recording } = useWorldPerception();
  const index = usePlaybackStore((s) =>
    recording ? frameIndexAtOrBefore(recording.frames, s.t) : -1,
  );
  const frame = recording?.frames[index];
  if (!frame) return null;
  const seen = frame.residentState;
  const truth = frame.truthState;
  const same = truth === null || truth === seen;
  return (
    <p className={styles.row} data-perception-now data-same={same ? 'true' : 'false'}>
      <span className={styles.part}>
        <span className={styles.key}>Seen</span>
        <StatusIcon tone={STATE_TEXT[seen].tone} size={12} />
        <strong>{label(seen)}</strong>
        <span className={styles.conf}>{frame.residentConfidence.toFixed(2)}</span>
      </span>
      <span className={styles.sep} aria-hidden>
        {same ? '·' : '≠'}
      </span>
      <span className={styles.part}>
        <span className={styles.key}>True</span>
        <span className={styles.truth}>{label(truth)}</span>
      </span>
    </p>
  );
}
