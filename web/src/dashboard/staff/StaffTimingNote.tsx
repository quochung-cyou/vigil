/**
 * The note under every response time of the simulated carers (audit C-09):
 * their timings are design values far faster than measured care-home
 * practice, so the short form sits under the number and the full note, with
 * its source, opens on hover. The words are vigil-world's, next to the
 * timings they describe (staff::TIMING_NOTE).
 */
import { STAFF_TIMING_NOTE } from '@/data/contract';
import styles from './StaffTimingNote.module.css';

export function StaffTimingNote() {
  return (
    <span className={styles.note} title={STAFF_TIMING_NOTE.full}>
      {STAFF_TIMING_NOTE.short}
    </span>
  );
}
