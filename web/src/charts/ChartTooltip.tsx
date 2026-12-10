import styles from './ChartTooltip.module.css';

export interface TooltipRow {
  key: string;
  label: string;
  value: string;
  color: string;
  mark: 'line' | 'dot';
}

export interface ChartTooltipProps {
  /** Pixel position of the anchor inside the chart box. */
  x: number;
  y: number;
  /** Width of the chart box, to flip the tooltip near the right edge. */
  boxWidth: number;
  title: string;
  rows: readonly TooltipRow[];
  footer?: string;
  /** Open upward from the anchor (its bottom edge at `y`), for anchors near a short chart's top. */
  above?: boolean;
}

/** One tooltip for every series at the hovered position. Values lead, labels follow. */
export function ChartTooltip({ x, y, boxWidth, title, rows, footer, above }: ChartTooltipProps) {
  const flip = x > boxWidth * 0.62;
  return (
    <div
      className={styles.tooltip}
      style={{
        left: flip ? undefined : x + 14,
        right: flip ? boxWidth - x + 14 : undefined,
        top: above ? y : Math.max(0, y - 12),
        transform: above ? 'translateY(-100%)' : undefined,
      }}
      role="presentation"
    >
      <div className={styles.title}>{title}</div>
      {rows.map((row) => (
        <div key={row.key} className={styles.row}>
          <svg width="14" height="10" aria-hidden className={styles.key}>
            {row.mark === 'line' ? (
              <line
                x1="1"
                x2="13"
                y1="5"
                y2="5"
                stroke={row.color}
                strokeWidth="2"
                strokeLinecap="round"
              />
            ) : (
              <circle cx="7" cy="5" r="4" fill={row.color} />
            )}
          </svg>
          <span className={styles.value}>{row.value}</span>
          <span className={styles.label}>{row.label}</span>
        </div>
      ))}
      {footer ? <div className={styles.footer}>{footer}</div> : null}
    </div>
  );
}
