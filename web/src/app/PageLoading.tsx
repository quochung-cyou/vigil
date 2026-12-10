import styles from './PageLoading.module.css';

/** A quiet placeholder while a page chunk or the recording loads. */
export function PageLoading({ label = 'Loading' }: { label?: string }) {
  return (
    <div className={styles.loading} role="status" aria-live="polite">
      <span className={styles.ring} aria-hidden />
      <span className={styles.label}>{label}</span>
    </div>
  );
}
