/**
 * The page's opening picture: the ceiling camera's IR stream around the
 * night's first fall (or bed exit), on a loop, with what the room node's
 * model found drawn over it frame by frame (PerceptionOverlay). The stream
 * is the night's own (`streamPathFor`, as the Twin's camera loads it). The
 * video runs on its own clock here; the overlay follows its currentTime.
 */
import { useEffect } from 'react';
import type { PerceptionRecording, PerceptionTiming } from '@/data/contract';
import { assetUrl } from '@/data/config';
import { streamPathFor } from '@/data/home/apartments';
import { clipView } from '@/data/renders/streamManifest';
import { useStreamStore } from '@/data/renders/streamStore';
import { formatRecordingClock } from '@/lib/format';
import { EmptyState } from '@/ui/EmptyState';
import { PerceptionOverlay } from '@/dashboard/apartment/pov/PerceptionOverlay';
import { loopWindow, type Moment } from './perceptionView';
import styles from './perception.module.css';

export interface HeroCameraProps {
  night: PerceptionRecording;
  /** Its measured timing, for the overlay's per-frame latency (null: not shown). */
  timing: PerceptionTiming | null;
  moment: Moment;
  startClockS: number;
}

export function HeroCamera({ night, timing, moment, startClockS }: HeroCameraProps) {
  const stream = useStreamStore();
  const load = stream.load;
  useEffect(() => {
    void load(assetUrl(streamPathFor(night.recording)));
  }, [load, night.recording]);

  const manifest = stream.manifest;
  const loop = loopWindow(night.frames, moment);
  // The IR clip that shows the moment's loop window, if one was published.
  const clip = manifest?.clips.find(
    (c) => c.channels.ir && c.t0 < loop.end && c.t0 + c.durationS > loop.start,
  );
  const m = manifest && clip ? clipView(manifest, clip) : null;
  const start = m ? Math.max(m.t0, loop.start) : 0;
  const end = m ? Math.min(m.t0 + m.durationS, loop.end) : 0;

  if (stream.status === 'idle' || stream.status === 'loading') {
    return <div className={styles.heroPlaceholder} aria-busy="true" />;
  }
  if (stream.status !== 'ready' || !manifest) {
    return <EmptyState compact icon="eye" title="Camera stream not in this build" />;
  }
  if (!m) {
    return (
      <EmptyState compact icon="eye" title={`No camera video of the ${moment.kind}`}>
        No published IR clip covers {formatRecordingClock(startClockS, loop.start)}–
        {formatRecordingClock(startClockS, loop.end)}.
      </EmptyState>
    );
  }
  if (m.recording !== night.recording) {
    return (
      <EmptyState compact icon="eye" title="The camera stream is of another recording">
        {m.recording} vs {night.recording}
      </EmptyState>
    );
  }
  const toStart = (el: HTMLVideoElement) => {
    el.currentTime = start - m.t0;
  };
  return (
    <figure className={styles.hero}>
      <div className={styles.heroStack} style={{ aspectRatio: `${m.width} / ${m.height}` }}>
        <video
          className={styles.heroVideo}
          data-shown="true"
          src={`${stream.baseUrl}${m.channels.ir}`}
          muted
          playsInline
          autoPlay
          preload="auto"
          disablePictureInPicture
          aria-label={`Ceiling camera, simulated 850 nm IR, the ${moment.kind} at ${formatRecordingClock(startClockS, moment.t)}`}
          onLoadedMetadata={(e) => toStart(e.currentTarget)}
          onTimeUpdate={(e) => {
            if (e.currentTarget.currentTime >= end - m.t0) toStart(e.currentTarget);
          }}
          onEnded={(e) => {
            toStart(e.currentTarget);
            void e.currentTarget.play().catch(() => undefined);
          }}
        />
        <PerceptionOverlay recording={night} timing={timing} stream={m} visible />
      </div>
      <figcaption className={styles.heroCaption}>
        <span className={styles.live} aria-hidden />
        The {moment.kind} at {formatRecordingClock(startClockS, moment.t)}, rendered again at{' '}
        {m.width}×{m.height} from the night&apos;s recording (the model&apos;s input was{' '}
        {night.spec.inputSize[0]}×{night.spec.inputSize[1]}) · {m.fps} fps video, model at{' '}
        {night.spec.rateHz} Hz
      </figcaption>
    </figure>
  );
}
