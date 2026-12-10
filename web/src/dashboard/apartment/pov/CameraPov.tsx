/**
 * What the ceiling camera sees: the radiometric optics simulator's video
 * clips (vigil-optics, renders/stream), rendered from the same recording
 * the twin plays and locked to the playback clock (SyncedVideo): the frame
 * on screen is the one the camera captured at the moment shown. The site
 * publishes camera video only for some windows of the recording (around
 * the recorded alarm episodes); between them the panel says there is none
 * and when the clips are. There is no substitute view: without the stream
 * the panel says so. The camera model's output for the same recording is
 * drawn over the picture (PerceptionOverlay), on by default.
 */
import { useEffect, useMemo, useState } from 'react';
import { assetUrl } from '@/data/config';
import {
  clipAt,
  clipWindows,
  RENDER_CHANNELS,
  streamFrameTime,
  type RenderChannel,
} from '@/data/renders/streamManifest';
import { useStreamStore } from '@/data/renders/streamStore';
import { useWorldPerception, useWorldPerceptionTiming } from '@/data/perception/stores';
import { useFeedStore } from '@/data/store/feedStore';
import { usePlaybackTime } from '@/data/store/hooks';
import { streamPathFor } from '@/data/home/apartments';
import { formatRecordingClock } from '@/lib/format';
import { EmptyState } from '@/ui/EmptyState';
import { Icon } from '@/ui/icons/Icon';
import { SegmentedControl } from '@/ui/SegmentedControl';
import { PerceptionOverlay } from './PerceptionOverlay';
import { SyncedVideo } from './SyncedVideo';
import styles from './pov.module.css';

const CHANNEL_LABEL: Record<RenderChannel, string> = {
  ir: 'IR',
  depth: 'Depth',
  seg: 'Seg',
  privacy: 'Privacy',
};

/** What each channel is, for the caption (the LED is 850 nm; vigil-optics sources). */
const CHANNEL_WHAT: Record<RenderChannel, string> = {
  ir: 'simulated 850 nm IR',
  depth: 'simulated depth',
  seg: 'simulated segmentation',
  privacy: 'privacy view',
};

export function CameraPov() {
  const stream = useStreamStore();
  const start = useFeedStore((s) => s.world?.meta.startClockS ?? 0);
  const t = usePlaybackTime(0.5);
  // Privacy view by default (PLAN §1a #7, §3: no image of the person leaves the node);
  // IR, depth and segmentation are the simulator's debug channels, chosen explicitly.
  const [channel, setChannel] = useState<RenderChannel>('privacy');
  const [showPerception, setShowPerception] = useState(true);
  const perception = useWorldPerception();
  const timing = useWorldPerceptionTiming();
  const loadStream = stream.load;
  // Each apartment's recording has its own camera stream (data/home/apartments.ts).
  const recordingId = useFeedStore((s) => s.world?.meta.id ?? null);

  useEffect(() => {
    if (recordingId) void loadStream(assetUrl(streamPathFor(recordingId)));
  }, [loadStream, recordingId]);

  const m = stream.manifest;
  // The clip covering the moment shown, if any.
  const view = m ? clipAt(m, t) : null;
  const available = useMemo(
    () => (view ? RENDER_CHANNELS.filter((c) => view.channels[c] !== undefined) : []),
    [view],
  );

  if (stream.status === 'idle' || stream.status === 'loading') {
    return <div className={styles.placeholder} aria-busy="true" />;
  }
  if (stream.status === 'absent') {
    return <EmptyState compact icon="eye" title="Camera stream not in this build" />;
  }
  if (stream.status === 'error' || !m) {
    return (
      <EmptyState compact icon="eye" title="Camera stream could not be read">
        {stream.error ?? undefined}
      </EmptyState>
    );
  }

  if (!view) {
    // A long episode is two pieces; the time between them is not published.
    const windows = clipWindows(m)
      .map(
        (w) =>
          `${formatRecordingClock(start, w.t0)}–${formatRecordingClock(start, w.t1)}` +
          (w.gapAfter ? ' … gap … ' : ', '),
      )
      .join('')
      .replace(/, $/, '');
    return (
      <EmptyState compact icon="eye" title={`No camera video at ${formatRecordingClock(start, t)}`}>
        Camera clip: these moments only. {windows}.
      </EmptyState>
    );
  }
  const shown = available.includes(channel) ? channel : (available[0] ?? 'ir');
  const at = formatRecordingClock(start, streamFrameTime(view, t));
  // Drawn only over the stream of the recording the perception was run on.
  const seen =
    perception.recording && perception.recording.recording === m.recording
      ? perception.recording
      : null;
  return (
    <div className={styles.pov}>
      <SyncedVideo
        key={view.clipId}
        baseUrl={stream.baseUrl}
        manifest={view}
        channel={shown}
        alt={`Ceiling camera, ${CHANNEL_WHAT[shown]}, at ${at}`}
      >
        {seen ? (
          <PerceptionOverlay
            recording={seen}
            timing={timing.timing}
            stream={view}
            visible={showPerception}
          />
        ) : null}
      </SyncedVideo>
      <div className={styles.row}>
        <div className={styles.controls}>
          <SegmentedControl<RenderChannel>
            size="sm"
            label="Image channel"
            value={shown}
            onChange={setChannel}
            options={available.map((c) => ({ value: c, label: CHANNEL_LABEL[c] }))}
          />
          {seen ? (
            <button
              type="button"
              className={styles.toggle}
              aria-pressed={showPerception}
              onClick={() => setShowPerception((on) => !on)}
            >
              <Icon name="eye" size={14} />
              Perception
            </button>
          ) : null}
        </div>
      </div>
      <span className={styles.caption} title={m.generator}>
        Ceiling camera · {CHANNEL_WHAT[shown]} · {m.fps} fps · t = {at} · camera clip: these moments
        only
      </span>
    </div>
  );
}
