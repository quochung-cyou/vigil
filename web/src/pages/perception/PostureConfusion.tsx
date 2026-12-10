/**
 * The shipped variant's posture confusion on the held-out test split, with
 * its table.
 */
import { ChartFrame } from '@/charts/ChartFrame';
import { DataTable } from '@/charts/DataTable';
import { ConfusionMatrix, RampKey } from './ConfusionMatrix';
import { formatPercent } from '@/lib/format';
import { postureShort, weakestPosture, type ConfusionView } from './perceptionView';

export function PostureConfusion({ view, variant }: { view: ConfusionView; variant: string }) {
  const weak = weakestPosture(view);
  return (
    <ChartFrame
      title="Posture: what it was, what the model said"
      subtitle={`${variant}, held-out test split; rows true, columns predicted, shade = share of the row`}
      legend={<RampKey />}
      note={
        <>
          &lsquo;Missed&rsquo;: no person found in the frame. Weakest posture:{' '}
          {postureShort(weak.posture)}, {formatPercent(weak.share, 0)} right; most often read as{' '}
          {postureShort(weak.confusedWith).toLowerCase()}.
        </>
      }
      table={() => (
        <DataTable
          caption="Posture confusion counts"
          rows={view.rows.map((r, i) => ({ r, i }))}
          rowKey={(x) => x.r}
          maxHeight={320}
          columns={[
            { key: 't', header: 'True \\ predicted', render: (x) => postureShort(x.r) },
            ...view.columns.map((c, j) => ({
              key: c,
              header: postureShort(c),
              align: 'right' as const,
              render: (x: { r: string; i: number }) => view.cells[x.i]?.[j]?.count ?? 0,
            })),
          ]}
        />
      )}
    >
      <ConfusionMatrix
        view={view}
        ariaLabel={`Posture confusion matrix for ${variant}, rows true posture, columns predicted`}
      />
    </ChartFrame>
  );
}
