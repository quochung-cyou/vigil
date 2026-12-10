/**
 * Opt-in GPU frame timing (`?gpuTiming=1`): wraps each rendered frame in a
 * WebGL2 timer query (EXT_disjoint_timer_query_webgl2), so the GPU cost of a
 * frame is measured on the GPU itself, independent of CPU load and vsync.
 * Every REPORT_EVERY frames it logs one summary line through console.warn,
 * which tools/perf_probe.mjs already collects. Without the flag (or without
 * the extension) it does nothing.
 */
import { useFrame, useThree } from '@react-three/fiber';
import { useEffect, useMemo, useRef } from 'react';
import { gpuTimingLine, gpuTimingRequested } from './gpuTiming';

const REPORT_EVERY = 300;
/** Runs before every other frame callback, and after the finishing pass. */
const FIRST = -100000;
const LAST = 100000;

interface TimerExt {
  TIME_ELAPSED_EXT: number;
  GPU_DISJOINT_EXT: number;
}

export function GpuTimer() {
  const gl = useThree((s) => s.gl);
  const enabled = useMemo(
    () => gpuTimingRequested(window.location.hash, window.location.search),
    [],
  );
  const ctx = gl.getContext() as WebGL2RenderingContext;
  const ext = useMemo(
    () =>
      enabled ? (ctx.getExtension('EXT_disjoint_timer_query_webgl2') as TimerExt | null) : null,
    [enabled, ctx],
  );
  const pending = useRef<WebGLQuery[]>([]);
  const active = useRef<WebGLQuery | null>(null);
  const samples = useRef<number[]>([]);

  useEffect(() => {
    if (enabled && !ext) console.warn('gpu-timing: EXT_disjoint_timer_query_webgl2 not available');
  }, [enabled, ext]);

  useFrame(() => {
    if (!ext || active.current) return;
    const q = ctx.createQuery();
    if (!q) return;
    ctx.beginQuery(ext.TIME_ELAPSED_EXT, q);
    active.current = q;
  }, FIRST);

  useFrame(() => {
    if (!ext || !active.current) return;
    ctx.endQuery(ext.TIME_ELAPSED_EXT);
    pending.current.push(active.current);
    active.current = null;
    const disjoint = Boolean(ctx.getParameter(ext.GPU_DISJOINT_EXT));
    while (pending.current.length) {
      const q = pending.current[0];
      if (!q || !ctx.getQueryParameter(q, ctx.QUERY_RESULT_AVAILABLE)) break;
      pending.current.shift();
      const ns = Number(ctx.getQueryParameter(q, ctx.QUERY_RESULT));
      ctx.deleteQuery(q);
      if (!disjoint) samples.current.push(ns / 1e6);
    }
    if (samples.current.length >= REPORT_EVERY) {
      console.warn(gpuTimingLine(samples.current));
      samples.current = [];
    }
  }, LAST);

  return null;
}
