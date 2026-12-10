/**
 * The end of an on-site check's form (ExitsCheck, StepDownsCheck): who
 * checked, why the entry cannot be saved yet, and the button that records it.
 */
import styles from '../Wizard.module.css';

export function CheckedOnSite({
  by,
  setBy,
  problem,
  busy,
  children,
}: {
  by: string;
  setBy: (by: string) => void;
  /** Why the entry cannot be saved yet; null once it can. */
  problem: string | null;
  busy: boolean;
  /** The submit button's words. */
  children: string;
}) {
  return (
    <>
      <label className={styles.field}>
        Who checked on site
        <input
          className={styles.input}
          value={by}
          maxLength={80}
          onChange={(e) => setBy(e.target.value)}
        />
      </label>
      {problem !== null ? <p className={styles.hint}>{problem}</p> : null}
      <div className={styles.actions}>
        <button type="submit" className={styles.primary} disabled={busy || problem !== null}>
          {children}
        </button>
      </div>
    </>
  );
}
