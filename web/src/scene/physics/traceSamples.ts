/**
 * The breathing trace drawn in 3D: chest displacement over a recent window.
 * With radar traces in the recording it is the radar pipeline's own
 * band-passed displacement; without them, the simulator's chest excursion.
 */
import type { RadarTrace, WorldFrame } from '@/data/contract';
import { sliceByTime } from '@/data/timeline/frameIndex';

export interface TracePoint {
  /** 0 at the start of the window, 1 at "now". */
  u: number;
  /** Displacement in metres. */
  displacementM: number;
}

export function traceFromFrames(
  frames: readonly WorldFrame[],
  personId: string,
  t: number,
  windowS: number,
): TracePoint[] {
  const out: TracePoint[] = [];
  for (const f of sliceByTime(frames, t - windowS, t)) {
    const p = f.people.find((q) => q.id === personId);
    if (!p) continue;
    out.push({ u: (f.t - (t - windowS)) / windowS, displacementM: p.breathM });
  }
  return out;
}

/**
 * The radar's displacement in the window ending at t. Gaps between segments
 * (the pipeline was not estimating) are drawn flat at zero.
 */
export function traceFromRadar(trace: RadarTrace, t: number, windowS: number): TracePoint[] {
  const start = t - windowS;
  const u = (time: number) => (time - start) / windowS;
  const out: TracePoint[] = [];
  for (const seg of trace.segments) {
    const end = seg.t0 + (seg.displacementMm.length - 1) * trace.dt;
    if (end < start || seg.t0 > t) continue;
    const first = Math.max(0, Math.ceil((start - seg.t0) / trace.dt));
    const last = Math.min(seg.displacementMm.length - 1, Math.floor((t - seg.t0) / trace.dt));
    if (seg.t0 > start) out.push({ u: u(seg.t0 - trace.dt), displacementM: 0 });
    for (let i = first; i <= last; i++) {
      out.push({ u: u(seg.t0 + i * trace.dt), displacementM: (seg.displacementMm[i] ?? 0) / 1000 });
    }
    if (end < t) out.push({ u: u(end + trace.dt), displacementM: 0 });
  }
  return out;
}

/** True when a radar segment covers time t (the pipeline is estimating). */
export function radarActiveAt(trace: RadarTrace, t: number): boolean {
  return trace.segments.some(
    (s) => t >= s.t0 && t <= s.t0 + (s.displacementMm.length - 1) * trace.dt,
  );
}

/** Fill a fixed-length xyz buffer by resampling the trace (missing ends hold zero / the edge). */
export function fillTraceBuffer(
  points: readonly TracePoint[],
  out: Float32Array,
  place: (u: number, displacementM: number) => [number, number, number],
): void {
  const n = out.length / 3;
  let j = 0;
  for (let i = 0; i < n; i++) {
    const u = n === 1 ? 1 : i / (n - 1);
    while (j < points.length - 1 && (points[j + 1] as TracePoint).u <= u) j++;
    const a = points[j];
    const b = points[j + 1];
    let d = a && u >= a.u ? a.displacementM : 0;
    if (a && b && b.u > a.u && u >= a.u) {
      d = a.displacementM + ((u - a.u) / (b.u - a.u)) * (b.displacementM - a.displacementM);
    }
    const p = place(u, d);
    out[i * 3] = p[0];
    out[i * 3 + 1] = p[1];
    out[i * 3 + 2] = p[2];
  }
}
