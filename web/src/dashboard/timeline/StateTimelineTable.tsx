import { DataTable, type Column } from '@/charts/DataTable';
import type { StateSegment } from '@/data/derive/stateSegments';
import { formatDuration, formatRecordingClock } from '@/lib/format';
import { stateLabel } from '@/dashboard/state/stateText';
import type { TimelineRow } from './TimelinePlot';

interface Row {
  source: string;
  segment: StateSegment;
}

export interface StateTimelineTableProps {
  rows: readonly TimelineRow[];
  startClockS: number;
}

/** Every segment of every ribbon row, in time order. */
export function StateTimelineTable({ rows, startClockS }: StateTimelineTableProps) {
  const data: Row[] = rows
    .flatMap((r) => r.segments.map((segment) => ({ source: r.label, segment })))
    .sort((a, b) => a.segment.start - b.segment.start);
  const columns: Column<Row>[] = [
    { key: 'src', header: 'Row', render: (r) => r.source },
    { key: 'state', header: 'State', render: (r) => stateLabel(r.segment.state) },
    {
      key: 'from',
      header: 'From',
      render: (r) => formatRecordingClock(startClockS, r.segment.start),
    },
    { key: 'to', header: 'To', render: (r) => formatRecordingClock(startClockS, r.segment.end) },
    {
      key: 'dur',
      header: 'Duration',
      align: 'right',
      render: (r) => formatDuration(r.segment.end - r.segment.start),
    },
  ];
  return (
    <DataTable
      caption="State segments"
      columns={columns}
      rows={data}
      rowKey={(r, i) => `${r.source}-${r.segment.start}-${i}`}
      maxHeight={220}
    />
  );
}
