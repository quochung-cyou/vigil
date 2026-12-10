/**
 * The ceiling camera's simulated stream for one channel, locked to the
 * playback clock: the frame on screen is always the one the camera captured
 * at the moment the twin is showing. A requestAnimationFrame loop reads the
 * clock imperatively (no React render per frame) and applies the sync policy
 * (videoSync.ts) to each mounted video.
 *
 * Switching channel mounts the new video beside the old one; the old one
 * stays on screen until the new one has a decoded frame, so the panel never
 * flashes blank. `children` are drawn over the videos in the same box (the
 * perception overlay).
 */
import { useCallback, useEffect, useRef, useState, type ReactNode } from 'react';
import type { RenderChannel, StreamView } from '@/data/renders/streamManifest';
import { usePlaybackStore } from '@/data/store/playbackStore';
import { syncStep } from './videoSync';
import styles from './pov.module.css';

export interface SyncedVideoProps {
  /** Directory the manifest's video files are relative to. */
  baseUrl: string;
  /** The clip being played (`clipAt`). */
  manifest: StreamView;
  channel: RenderChannel;
  alt: string;
  /** Drawn over the videos, in the same box. */
  children?: ReactNode;
}

interface Tracked {
  el: HTMLVideoElement;
  lastSeekMs: number;
}

export function SyncedVideo({ baseUrl, manifest, channel, alt, children }: SyncedVideoProps) {
  const [shown, setShown] = useState<RenderChannel>(channel);
  const [failed, setFailed] = useState<RenderChannel | null>(null);
  const videos = useRef(new Map<RenderChannel, Tracked>());

  useEffect(() => {
    let frame = 0;
    const tick = () => {
      const clock = usePlaybackStore.getState();
      const now = performance.now();
      for (const tracked of videos.current.values()) {
        const el = tracked.el;
        if (el.readyState < HTMLMediaElement.HAVE_METADATA) continue;
        const a = syncStep(
          clock,
          { time: el.currentTime, paused: el.paused, seeking: el.seeking },
          manifest,
          now,
          tracked.lastSeekMs,
        );
        if (a.pause) el.pause();
        if (a.rate !== null && el.playbackRate !== a.rate) el.playbackRate = a.rate;
        if (a.seekTo !== null) {
          el.currentTime = a.seekTo;
          tracked.lastSeekMs = now;
        }
        if (a.play) void el.play().catch(() => undefined);
      }
      frame = requestAnimationFrame(tick);
    };
    frame = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(frame);
  }, [manifest]);

  const register = useCallback((c: RenderChannel, el: HTMLVideoElement | null) => {
    if (el) videos.current.set(c, { el, lastSeekMs: -Infinity });
    else videos.current.delete(c);
  }, []);

  const mounted: RenderChannel[] = shown === channel ? [shown] : [shown, channel];
  return (
    <div
      className={styles.stack}
      style={{ aspectRatio: `${manifest.width} / ${manifest.height}` }}
      role="img"
      aria-label={alt}
    >
      {mounted.map((c) => {
        const file = manifest.channels[c];
        if (!file) return null;
        return (
          <video
            key={c}
            ref={(el) => register(c, el)}
            className={styles.video}
            data-stream-video={c}
            data-shown={c === shown ? 'true' : undefined}
            style={{ opacity: c === shown ? 1 : 0 }}
            src={`${baseUrl}${file}`}
            muted
            playsInline
            preload="auto"
            disablePictureInPicture
            aria-hidden
            onLoadedData={() => {
              if (c === channel && c !== shown) setShown(c);
            }}
            onSeeked={() => {
              if (c === channel && c !== shown) setShown(c);
            }}
            onError={() => setFailed(c)}
          />
        );
      })}
      {children}
      {failed === channel ? (
        <span className={styles.streamError} role="status">
          Camera stream failed to load
        </span>
      ) : null}
    </div>
  );
}
