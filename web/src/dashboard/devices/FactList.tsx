import { splitFactSource } from '@/lib/format';
import styles from './FactList.module.css';

/** Verified facts with their sources, e.g. inside a tooltip. */
export function FactList({ facts }: { facts: readonly string[] }) {
  if (facts.length === 0) return <span className={styles.none}>No facts recorded</span>;
  return (
    <ul className={styles.list}>
      {facts.map((fact) => {
        const { text, source } = splitFactSource(fact);
        return (
          <li key={fact} className={styles.fact}>
            <span>{text}</span>
            {source ? <span className={styles.source}>{source}</span> : null}
          </li>
        );
      })}
    </ul>
  );
}
