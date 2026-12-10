import { useState, type ReactNode } from 'react';
import { Icon } from '@/ui/icons/Icon';
import { SegmentedControl } from '@/ui/SegmentedControl';
import styles from './ChartFrame.module.css';

export type ChartView = 'chart' | 'table';

export interface ChartFrameProps {
  title: string;
  subtitle?: ReactNode;
  /** Shown under the header when the chart has two or more series. */
  legend?: ReactNode;
  /** The accessible twin of the chart. Rendered only in table view. */
  table: () => ReactNode;
  /** A short caption under the chart (method, units, caveats). */
  note?: ReactNode;
  children: ReactNode;
  initialView?: ChartView;
}

/** Title, legend, chart/table toggle and caption around one chart. */
export function ChartFrame({
  title,
  subtitle,
  legend,
  table,
  note,
  children,
  initialView = 'chart',
}: ChartFrameProps) {
  const [view, setView] = useState<ChartView>(initialView);
  return (
    <figure className={styles.frame}>
      <header className={styles.header}>
        <div className={styles.heading}>
          <h3 className={styles.title}>{title}</h3>
          {subtitle ? <p className={styles.subtitle}>{subtitle}</p> : null}
        </div>
        <SegmentedControl<ChartView>
          size="sm"
          label={`${title}: view as`}
          value={view}
          onChange={setView}
          options={[
            { value: 'chart', label: <Icon name="chart" size={14} />, ariaLabel: 'Chart' },
            { value: 'table', label: <Icon name="table" size={14} />, ariaLabel: 'Table' },
          ]}
        />
      </header>
      {legend && view === 'chart' ? <div className={styles.legend}>{legend}</div> : null}
      <div className={styles.body}>{view === 'chart' ? children : table()}</div>
      {note ? <figcaption className={styles.note}>{note}</figcaption> : null}
    </figure>
  );
}
