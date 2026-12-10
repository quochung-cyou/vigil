/**
 * The stage kit's one loader: shown over a stage until its scene is ready,
 * with the real progress of the data it waits for (data/load/loadProgress)
 * and, after the downloads, the parse and the scene preparation steps: the
 * GPU warm-up's own counts (textures uploaded and programs built, of those
 * found so far) while it runs. A stage is never a blank rectangle.
 */
import { createStore, useStore, type StoreApi } from 'zustand';
import { useLoadProgress, loadSummary } from '@/data/load/loadProgress';
import styles from './StageLoader.module.css';

/** Steps done of those known (the scene's GPU warm-up, scene/SceneWarmup). */
export interface StageSteps {
  done: number;
  total: number;
}

const NO_STEPS = createStore<StageSteps>(() => ({ done: 0, total: 0 }));

function megabytes(bytes: number): string {
  return `${(bytes / 1e6).toFixed(bytes < 1e7 ? 1 : 0)} MB`;
}

export function StageLoader({
  preparing = 'Preparing the 3D view',
  warmup = null,
}: {
  preparing?: string;
  /** The canvas's GPU warm-up while it runs (null once it is done). */
  warmup?: StoreApi<StageSteps> | null;
}) {
  const items = useLoadProgress((s) => s.items);
  const steps = useStore(warmup ?? NO_STEPS);
  const s = loadSummary(items);
  let line = preparing;
  let fraction: number | null = null;
  if (s.phase === 'download') {
    fraction = s.total ? Math.min(1, s.loaded / s.total) : null;
    line =
      s.total !== null
        ? `${s.label ?? 'Loading'} · ${megabytes(s.loaded)} of ${megabytes(s.total)}`
        : `${s.label ?? 'Loading'} · ${megabytes(s.loaded)}`;
  } else if (s.phase === 'parse') {
    fraction = 1;
    line = `${s.label ?? 'Data'} · reading`;
  } else if (s.phase === 'error') {
    line = `${s.label ?? 'Data'} could not be loaded`;
  } else if (warmup && steps.total > 0) {
    fraction = Math.min(1, steps.done / steps.total);
    line = `Preparing the scene · ${steps.done} of ${steps.total}`;
  }
  return (
    <div className={styles.loader} role="status" aria-live="polite">
      <div className={styles.track} data-indeterminate={fraction === null ? 'true' : undefined}>
        <div
          className={styles.bar}
          style={fraction === null ? undefined : { transform: `scaleX(${fraction})` }}
        />
      </div>
      <span className={styles.label}>{line}</span>
    </div>
  );
}
