/**
 * What the robot's own cameras gave, locked to the playback clock
 * (robotStream.ts; docs/ROBOT_SENSORS.md):
 * - Silhouette: the carer's default view (docs/PLAN.md §1a #7), the person
 *   as the robot's depth perception labels them;
 * - Depth: what the RealSense D435 measured;
 * - Head camera: only while its privacy shutter is open.
 *
 * Frames exist only while a camera is on; at any other time the panel says
 * why there is no picture (the shutter is closed, the robot is docked),
 * which is the product's real state, not a missing asset.
 */
import { useEffect, useRef, useState } from 'react';
import type { RobotVideo } from '@/data/contract';
import { assetUrl } from '@/data/config';
import { useFeedStore } from '@/data/store/feedStore';
import { usePlaybackStore } from '@/data/store/playbackStore';
import { EmptyState } from '@/ui/EmptyState';
import { SegmentedControl } from '@/ui/SegmentedControl';
import {
  frameAt,
  maxGapS,
  ROBOT_STREAM_DIR,
  useRobotStreamStore,
  videoTimeOf,
  type RobotView,
} from './robotStream';
import styles from './pov.module.css';

const OFF: Record<RobotView, { now: string; never: string }> = {
  head: {
    now: 'Shutter closed. The head camera opens only in an emergency with the resident’s prior consent, or for a call the resident starts.',
    never: 'The head camera’s shutter stayed closed for this whole recording.',
  },
  silhouette: {
    now: 'Depth camera off: the robot is in its dock.',
    never: 'The robot did not leave its dock in this recording.',
  },
  depth: {
    now: 'Depth camera off: the robot is in its dock.',
    never: 'The robot did not leave its dock in this recording.',
  },
};

/** One robot video, showing the frame of the playback time (a seek per frame change, no React render per frame). */
function FrameLockedVideo({ video, off }: { video: RobotVideo; off: string }) {
  const el = useRef<HTMLVideoElement>(null);
  const shown = useRef<number | null | undefined>(undefined);
  const [on, setOn] = useState(false);
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    let raf = 0;
    const tick = () => {
      const v = el.current;
      const i = frameAt(video, usePlaybackStore.getState().t, maxGapS(video));
      if (v && v.readyState >= HTMLMediaElement.HAVE_METADATA && i !== shown.current) {
        shown.current = i;
        if (i !== null && !v.seeking) v.currentTime = videoTimeOf(video, i);
        setOn(i !== null);
      }
      raf = requestAnimationFrame(tick);
    };
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
  }, [video]);
  return (
    <div className={styles.stack} style={{ aspectRatio: `${video.width} / ${video.height}` }}>
      <video
        ref={el}
        className={styles.video}
        style={{ opacity: on && !failed ? 1 : 0 }}
        src={assetUrl(`${ROBOT_STREAM_DIR}${video.file}`)}
        muted
        playsInline
        preload="auto"
        onLoadedMetadata={() => {
          shown.current = undefined;
        }}
        onError={() => setFailed(true)}
      />
      {failed ? (
        <div className={styles.streamError}>The video could not be loaded.</div>
      ) : !on ? (
        <div className={styles.streamError}>{off}</div>
      ) : null}
    </div>
  );
}

export function RobotPov() {
  const world = useFeedStore((s) => s.world);
  const kind = useFeedStore((s) => s.kind);
  const recordingId = world?.meta.id ?? null;
  const status = useRobotStreamStore((s) => s.status);
  const manifest = useRobotStreamStore((s) => s.manifest);
  const error = useRobotStreamStore((s) => s.error);
  const load = useRobotStreamStore((s) => s.load);
  const [view, setView] = useState<RobotView>('silhouette');
  useEffect(() => {
    // Replays are checked against the site's manifest entry of this recording.
    if (recordingId) load(recordingId, kind === 'replay');
  }, [recordingId, kind, load]);

  if (status === 'absent')
    return <EmptyState compact icon="eye" title="No robot camera video for this recording" />;
  if (status === 'error')
    return (
      <EmptyState compact icon="eye" title="Robot camera streams could not be used">
        {error}
      </EmptyState>
    );
  if (!manifest) return <div className={styles.placeholder} />;
  const video = manifest[view];
  return (
    <div className={styles.pov}>
      <div className={styles.row}>
        <SegmentedControl<RobotView>
          size="sm"
          label="Robot camera"
          value={view}
          onChange={setView}
          options={[
            { value: 'silhouette', label: 'Silhouette' },
            { value: 'depth', label: 'Depth' },
            { value: 'head', label: 'Head camera' },
          ]}
        />
      </div>
      {video ? (
        <FrameLockedVideo key={view} video={video} off={OFF[view].now} />
      ) : (
        <div className={styles.stack} style={{ aspectRatio: '16 / 9' }}>
          <div className={styles.streamError}>{OFF[view].never}</div>
        </div>
      )}
      <p className={styles.caption}>{video?.description ?? ''}</p>
    </div>
  );
}
