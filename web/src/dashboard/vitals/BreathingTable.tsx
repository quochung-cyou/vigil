import type { BreathingSample } from '@/data/contract';
import { DataTable, type Column } from '@/charts/DataTable';
import { formatNumber, formatRecordingClock, formatSigned } from '@/lib/format';
import { sourceLabel } from '@/dashboard/alarms/severity';

export interface BreathingTableProps {
  samples: readonly BreathingSample[];
  startClockS: number;
  maxHeight?: number;
}

/** The table twin of the breathing chart: every estimate with its truth and context. */
export function BreathingTable({ samples, startClockS, maxHeight }: BreathingTableProps) {
  const columns: Column<BreathingSample>[] = [
    { key: 't', header: 'Time', render: (s) => formatRecordingClock(startClockS, s.t) },
    {
      key: 'rate',
      header: 'Estimate /min',
      align: 'right',
      render: (s) => formatNumber(s.rateBpm, 1),
    },
    {
      key: 'truth',
      header: 'Truth /min',
      align: 'right',
      render: (s) => formatNumber(s.truthBpm, 1),
    },
    {
      key: 'err',
      header: 'Error',
      align: 'right',
      render: (s) => formatSigned(s.rateBpm - s.truthBpm, 2),
    },
    { key: 'src', header: 'Source', render: (s) => sourceLabel(s.source) },
    { key: 'snr', header: 'SNR dB', align: 'right', render: (s) => formatNumber(s.snrDb, 1) },
    { key: 'd', header: 'Distance m', align: 'right', render: (s) => formatNumber(s.distanceM, 2) },
    { key: 'q', header: 'Quality', align: 'right', render: (s) => formatNumber(s.quality, 1) },
  ];
  return (
    <DataTable
      caption="Breathing rate estimates and simulator truth"
      columns={columns}
      rows={samples}
      rowKey={(s) => `${s.t}:${s.source}`}
      maxHeight={maxHeight}
      empty="No breathing estimate yet."
    />
  );
}
