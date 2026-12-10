/**
 * The model card: what runs on the room node, from the scored spec and the
 * shipped files; the test split.
 */
import type { PerceptionSpec } from '@/data/contract';
import type { PerceptionScores } from '@/data/perception/scores';
import { Card } from '@/ui/Card';
import { formatCount, formatMegabytes, type VariantView } from './perceptionView';
import styles from './perception.module.css';

export function ModelCard({
  spec,
  scores,
  views,
  cameraHeight,
}: {
  spec: PerceptionSpec;
  scores: PerceptionScores;
  views: readonly VariantView[];
  /** Camera frame height the input pads (null if no stream to derive it from). */
  cameraHeight: number | null;
}) {
  const [train, val, test] = scores.eval.datasetFrames;
  const params = Number(spec.params);
  const macs = Number(spec.macs);
  return (
    <Card
      title="Model card"
      subtitle={`VigilNet: segmentation, posture and ${spec.keypoints.length} keypoints in one pass`}
    >
      <dl className={styles.facts}>
        <div>
          <dt>Parameters</dt>
          <dd>{params.toLocaleString('en-GB')}</dd>
        </div>
        <div>
          <dt>Compute</dt>
          <dd>{formatCount(macs)}MAC / frame</dd>
        </div>
        {views.map((v) => (
          <div key={v.variant}>
            <dt>{v.label} file</dt>
            <dd>{formatMegabytes(v.model.bytes)}</dd>
          </div>
        ))}
        <div>
          <dt>Input</dt>
          <dd>
            {spec.inputSize[0]}×{spec.inputSize[1]} 8-bit IR
            {cameraHeight !== null ? ` (camera ${spec.inputSize[0]}×${cameraHeight}, padded)` : ''}
          </dd>
        </div>
        <div>
          <dt>Rate</dt>
          <dd>{spec.rateHz} Hz</dd>
        </div>
        <div className={styles.wide}>
          <dt>Runtime</dt>
          <dd>{spec.runtime}</dd>
        </div>
        <div className={styles.wide}>
          <dt>Outputs</dt>
          <dd>
            {spec.classes.length} pixel classes · {scores.eval.postureClasses.length} postures ·{' '}
            {spec.keypoints.length} keypoints
          </dd>
        </div>
        <div className={styles.wide}>
          <dt>Data (train / val / test frames)</dt>
          <dd>
            {train.toLocaleString('en-GB')} / {val.toLocaleString('en-GB')} /{' '}
            {test.toLocaleString('en-GB')}
          </dd>
        </div>
        <div className={styles.wide}>
          <dt>Test split</dt>
          <dd className={styles.prose}>{scores.eval.testSplit}</dd>
        </div>
      </dl>
    </Card>
  );
}
