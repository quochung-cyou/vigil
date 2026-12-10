import { useFeedStore } from '@/data/store/feedStore';
import type { FeedStatus } from '@/data/feeds/Feed';
import { Icon } from '@/ui/icons/Icon';
import styles from './FeedStatusPill.module.css';

const DETAIL: Partial<Record<FeedStatus, string>> = {
  loading: 'Loading',
  ready: 'Simulated recording',
  error: 'Not available',
};

/**
 * Where the 3D pages' data comes from (the replayed recording) and its health. The published
 * recordings hold no robot walker errand (walker delivery was descoped on 2026-11-15), so the
 * pill carries no descope notice; the claims probe blocks a page that shows one without it.
 */
export function FeedStatusPill() {
  const status = useFeedStore((s) => s.status);
  const healthy = status === 'ready';
  return (
    <span className={styles.pill} data-kind="replay" data-healthy={healthy || undefined}>
      <span className={styles.dot} aria-hidden />
      <Icon name="replay" size={14} />
      <span className={styles.label}>Replay</span>
      <span className={styles.detail}>{DETAIL[status] ?? 'Idle'}</span>
    </span>
  );
}
