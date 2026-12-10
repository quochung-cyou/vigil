import styles from './Legend.module.css';

export interface LegendItem {
  label: string;
  color: string;
  /** The key mirrors the mark: a stroke for lines, a swatch for areas, a dot for points. */
  mark: 'line' | 'rect' | 'dot';
  width?: number;
}

export function Legend({ items }: { items: readonly LegendItem[] }) {
  return (
    <ul className={styles.legend}>
      {items.map((item) => (
        <li key={item.label} className={styles.item}>
          <svg width="18" height="10" aria-hidden className={styles.key}>
            {item.mark === 'line' ? (
              <line
                x1="1"
                x2="17"
                y1="5"
                y2="5"
                stroke={item.color}
                strokeWidth={item.width ?? 2}
                strokeLinecap="round"
              />
            ) : item.mark === 'rect' ? (
              <rect x="2" y="1" width="14" height="8" rx="2" fill={item.color} />
            ) : (
              <circle cx="9" cy="5" r="4" fill={item.color} />
            )}
          </svg>
          <span>{item.label}</span>
        </li>
      ))}
    </ul>
  );
}
