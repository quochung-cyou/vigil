/**
 * A stage whose scene cannot mount yet (its recording is still downloading
 * or being read): the canvas's own backdrop with the stage loader at the
 * same place, so the page around it paints at once and the loader carries on
 * unchanged when the canvas takes over.
 */
import { StageLoader } from './StageLoader';
import styles from './StagePlaceholder.module.css';

export function StagePlaceholder({ label }: { label: string }) {
  return (
    <div className={styles.placeholder} role="img" aria-label={label}>
      <StageLoader />
    </div>
  );
}
