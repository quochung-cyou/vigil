/**
 * A hairline at the top of the page while it is opening: a route's code is
 * loading (the router's navigation state) or data is downloading (the
 * loaders' real progress, data/load/loadProgress). With every byte count
 * known it fills by bytes; otherwise it sweeps, on the compositor, so it
 * keeps moving while the main thread builds a scene. Nothing is estimated.
 */
import { useNavigation } from 'react-router';
import { loadSummary, useLoadProgress } from '@/data/load/loadProgress';
import { openingProgress } from './openingProgress';
import styles from './RouteProgress.module.css';

export function RouteProgress() {
  const navigation = useNavigation();
  const summary = loadSummary(useLoadProgress((s) => s.items));
  const { visible, fraction } = openingProgress(navigation.state !== 'idle', summary);
  return (
    <div
      className={styles.track}
      data-visible={visible || undefined}
      data-indeterminate={visible && fraction === null ? 'true' : undefined}
      role="progressbar"
      aria-label="Opening the page"
      aria-hidden={!visible}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={fraction === null ? undefined : Math.round(fraction * 100)}
    >
      <div
        className={styles.bar}
        style={fraction === null ? undefined : { transform: `scaleX(${fraction})` }}
      />
    </div>
  );
}
