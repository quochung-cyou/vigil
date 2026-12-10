import type { ReactNode } from 'react';
import { isRecordingError } from '@/data/feeds/recordingErrors';
import { useFeedStore } from '@/data/store/feedStore';
import { EmptyState } from '@/ui/EmptyState';
import { PageLoading } from './PageLoading';
import { RECORD_COMMAND } from './recordCommand';

/** Renders children only once the feed knows the world; explains loading and failures. */
export function FeedGate({ children }: { children: ReactNode }) {
  const world = useFeedStore((s) => s.world);
  const status = useFeedStore((s) => s.status);
  const error = useFeedStore((s) => s.error);

  if (world) return children;
  if (status === 'error' && error) {
    if (isRecordingError(error) && error.kind === 'not-found') {
      return (
        <EmptyState
          icon="replay"
          title="The recording has not been generated yet"
          code={RECORD_COMMAND}
        >
          The site replays a scenario computed by the Rust simulator. Run this from{' '}
          <code>web/</code>, then reload.
        </EmptyState>
      );
    }
    return <EmptyState title="The world could not be loaded" code={error.message} />;
  }
  return <PageLoading label="Loading the recording" />;
}
