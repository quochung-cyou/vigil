/**
 * What the room node's camera model found, drawn over the camera stream.
 * Frame-exact with the picture: a requestAnimationFrame loop reads the shown
 * video's own currentTime (not the playback clock, which the video trails
 * by up to its sync tolerance), takes the latest perception frame captured
 * at or before that video frame, and redraws only when that frame or the
 * canvas size changes. Mounted inside SyncedVideo's stack; draws nothing
 * while hidden.
 */
import { useEffect, useMemo, useRef } from 'react';
import type { PerceptionRecording, PerceptionTiming } from '@/data/contract';
import { frameIndexForVideo } from '@/data/perception/frameLookup';
import { frameLatencies } from '@/data/perception/timing';
import type { StreamView } from '@/data/renders/streamManifest';
import { drawPerceptionFrame, type OverlayColors, type OverlayStyle } from './drawPerception';
import {
  cameraFrameSize,
  cameraToBox,
  skeletonEdges,
  type ObjectFit,
  type Size,
} from './overlayGeometry';
import styles from './pov.module.css';

export interface PerceptionOverlayProps {
  recording: PerceptionRecording;
  /** Its timing file (each frame's latency, in the corner chip); null: none loaded. */
  timing: PerceptionTiming | null;
  stream: Pick<StreamView, 't0' | 'fps' | 'width' | 'height'>;
  visible: boolean;
}

/** Each frame's latency, ms, or null without a timing file or with one of other frames. */
function latenciesOf(
  recording: PerceptionRecording,
  timing: PerceptionTiming | null,
): number[] | null {
  if (!timing) return null;
  try {
    return frameLatencies(recording, timing);
  } catch (e) {
    console.warn(
      `perception overlay: no latency shown: ${e instanceof Error ? e.message : String(e)}`,
    );
    return null;
  }
}

function readColors(el: Element): OverlayColors {
  const css = getComputedStyle(el);
  const v = (name: string) => css.getPropertyValue(name).trim();
  return {
    resident: v('--accent-resident'),
    staff: v('--accent-staff'),
    walker: v('--accent-violet'),
    robot: v('--accent-amber'),
    ink: v('--ink-primary'),
    chip: 'rgba(12, 12, 14, 0.74)',
  };
}

function objectFitOf(video: HTMLVideoElement): ObjectFit {
  const fit = getComputedStyle(video).objectFit;
  return fit === 'cover' || fit === 'fill' ? fit : 'contain';
}

export function PerceptionOverlay({ recording, timing, stream, visible }: PerceptionOverlayProps) {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const visibleRef = useRef(visible);
  useEffect(() => {
    visibleRef.current = visible;
  }, [visible]);
  const edges = useMemo(() => skeletonEdges(recording.spec.keypoints), [recording.spec.keypoints]);
  const latencies = useMemo(() => latenciesOf(recording, timing), [recording, timing]);
  const camera = useMemo<Size | null>(() => {
    try {
      return cameraFrameSize(recording.spec, { width: stream.width, height: stream.height });
    } catch {
      return null;
    }
  }, [recording.spec, stream.width, stream.height]);

  useEffect(() => {
    const canvas = canvasRef.current;
    const ctx = canvas?.getContext('2d');
    if (!canvas || !ctx || !camera) return;
    const style: OverlayStyle = {
      colors: readColors(canvas),
      dpr: 1,
      variant: recording.spec.int8 ? 'INT8' : 'FP32',
    };
    const box: Size = { width: 0, height: 0 };
    const videoSize: Size = { width: 0, height: 0 };
    let video: HTMLVideoElement | null = null;
    let fit: ObjectFit = 'contain';
    let drawn = -2;
    let dirty = true;
    const observer = new ResizeObserver(() => {
      dirty = true;
    });
    observer.observe(canvas);

    let raf = 0;
    const tick = () => {
      raf = requestAnimationFrame(tick);
      if (!visibleRef.current) {
        if (drawn !== -2) {
          ctx.clearRect(0, 0, canvas.width, canvas.height);
          drawn = -2;
        }
        return;
      }
      if (!video || !video.isConnected || video.dataset.shown !== 'true') {
        video =
          canvas.parentElement?.querySelector<HTMLVideoElement>('video[data-shown="true"]') ?? null;
        if (video) fit = objectFitOf(video);
        dirty = true;
      }
      if (!video || video.readyState < HTMLMediaElement.HAVE_CURRENT_DATA) return;
      if (dirty) {
        const dpr = Math.min(2, window.devicePixelRatio || 1);
        const w = Math.round(canvas.clientWidth * dpr);
        const h = Math.round(canvas.clientHeight * dpr);
        if (canvas.width !== w || canvas.height !== h) {
          canvas.width = w;
          canvas.height = h;
        }
        style.dpr = dpr;
        box.width = w;
        box.height = h;
        videoSize.width = video.videoWidth || stream.width;
        videoSize.height = video.videoHeight || stream.height;
      }
      const i = frameIndexForVideo(recording.frames, video.currentTime, stream.t0, stream.fps);
      if (i === drawn && !dirty) return;
      const map = cameraToBox(camera, videoSize, box, fit);
      drawPerceptionFrame(
        ctx,
        recording.frames[i] ?? null,
        latencies?.[i] ?? null,
        edges,
        map,
        style,
      );
      drawn = i;
      dirty = false;
    };
    raf = requestAnimationFrame(tick);
    return () => {
      cancelAnimationFrame(raf);
      observer.disconnect();
    };
  }, [recording, latencies, stream.t0, stream.fps, stream.width, stream.height, camera, edges]);

  if (!camera) {
    return (
      <span className={styles.overlayNote} role="status">
        Perception does not match this camera stream
      </span>
    );
  }
  return (
    <canvas
      ref={canvasRef}
      className={styles.overlay}
      data-perception-overlay
      style={{ visibility: visible ? 'visible' : 'hidden' }}
      aria-hidden
    />
  );
}
