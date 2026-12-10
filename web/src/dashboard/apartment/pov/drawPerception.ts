/**
 * Draws one perception frame over the camera video: a box, the keypoint
 * skeleton and a label (role, track, state and the posture's pixel-vote
 * confidence) per person, dashed boxes for the walking aid and the robot,
 * and a corner chip with the model's variant and its latency on that frame
 * (from the perception's timing file, when there is one). Pure canvas
 * drawing from the frame and a camera→canvas pixel map; called only when
 * the perception frame or the canvas size changes.
 */
import type { PerceivedObject, PerceivedPerson, PerceptionFrame } from '@/data/contract';
import { postureState } from '@/data/perception/postureState';
import { STATE_TEXT } from '@/dashboard/state/stateText';
import type { PixelMap } from './overlayGeometry';

/** Keypoints below this confidence are not drawn (the heatmap found no clear peak). */
export const KEYPOINT_MIN_CONFIDENCE = 0.3;

export interface OverlayColors {
  resident: string;
  staff: string;
  walker: string;
  robot: string;
  ink: string;
  chip: string;
}

export interface OverlayStyle {
  colors: OverlayColors;
  /** Canvas pixels per CSS pixel. */
  dpr: number;
  /** Variant shown in the corner chip ("INT8" / "FP32"). */
  variant: string;
}

const DASH: number[] = [];
const NO_DASH: number[] = [];

export function personLabel(p: PerceivedPerson): string {
  const state = STATE_TEXT[postureState(p)].label;
  return `${p.role} #${p.trackId} · ${state} ${p.postureConfidence.toFixed(2)}`;
}

function roleColor(p: PerceivedPerson, c: OverlayColors): string {
  return p.role === 'Resident' ? c.resident : c.staff;
}

function rect(b: readonly number[], m: PixelMap) {
  const x0 = m.ox + (b[0] as number) * m.sx;
  const y0 = m.oy + (b[1] as number) * m.sy;
  const x1 = m.ox + (b[2] as number) * m.sx;
  const y1 = m.oy + (b[3] as number) * m.sy;
  return { x0, y0, x1, y1 };
}

function chip(
  ctx: CanvasRenderingContext2D,
  text: string,
  x: number,
  y: number,
  dot: string,
  s: OverlayStyle,
  canvasWidth: number,
) {
  const d = s.dpr;
  const pad = 4 * d;
  const dotR = 2.5 * d;
  const h = 15 * d;
  const w = ctx.measureText(text).width + pad * 3 + dotR * 2;
  const cx = Math.max(0, Math.min(canvasWidth - w, x));
  ctx.fillStyle = s.colors.chip;
  ctx.beginPath();
  ctx.roundRect(cx, y, w, h, 4 * d);
  ctx.fill();
  ctx.fillStyle = dot;
  ctx.beginPath();
  ctx.arc(cx + pad + dotR, y + h / 2, dotR, 0, Math.PI * 2);
  ctx.fill();
  ctx.fillStyle = s.colors.ink;
  ctx.fillText(text, cx + pad * 2 + dotR * 2, y + h / 2 + 0.5 * d);
  return h;
}

function drawObject(
  ctx: CanvasRenderingContext2D,
  o: PerceivedObject,
  name: string,
  color: string,
  m: PixelMap,
  s: OverlayStyle,
  canvasWidth: number,
) {
  const d = s.dpr;
  const r = rect(o.bboxPx, m);
  DASH.length = 0;
  DASH.push(4 * d, 3 * d);
  ctx.setLineDash(DASH);
  ctx.strokeStyle = color;
  ctx.lineWidth = 1.25 * d;
  ctx.strokeRect(r.x0, r.y0, r.x1 - r.x0, r.y1 - r.y0);
  ctx.setLineDash(NO_DASH);
  const h = 15 * d;
  chip(
    ctx,
    name,
    r.x0,
    r.y1 + h + 2 * d > ctx.canvas.height ? r.y0 - h - 2 * d : r.y1 + 2 * d,
    color,
    s,
    canvasWidth,
  );
}

function drawPerson(
  ctx: CanvasRenderingContext2D,
  p: PerceivedPerson,
  edges: Int16Array,
  m: PixelMap,
  s: OverlayStyle,
  canvasWidth: number,
) {
  const d = s.dpr;
  const color = roleColor(p, s.colors);
  const r = rect(p.bboxPx, m);
  const w = r.x1 - r.x0;
  const h = r.y1 - r.y0;
  // Thin box with firmer corners.
  ctx.globalAlpha = 0.55;
  ctx.strokeStyle = color;
  ctx.lineWidth = 1 * d;
  ctx.strokeRect(r.x0, r.y0, w, h);
  ctx.globalAlpha = 1;
  const k = Math.min(8 * d, w / 3, h / 3);
  ctx.lineWidth = 2 * d;
  ctx.beginPath();
  ctx.moveTo(r.x0, r.y0 + k);
  ctx.lineTo(r.x0, r.y0);
  ctx.lineTo(r.x0 + k, r.y0);
  ctx.moveTo(r.x1 - k, r.y0);
  ctx.lineTo(r.x1, r.y0);
  ctx.lineTo(r.x1, r.y0 + k);
  ctx.moveTo(r.x1, r.y1 - k);
  ctx.lineTo(r.x1, r.y1);
  ctx.lineTo(r.x1 - k, r.y1);
  ctx.moveTo(r.x0 + k, r.y1);
  ctx.lineTo(r.x0, r.y1);
  ctx.lineTo(r.x0, r.y1 - k);
  ctx.stroke();

  // Skeleton.
  const kp = p.keypoints;
  ctx.lineWidth = 1.5 * d;
  ctx.strokeStyle = s.colors.ink;
  ctx.globalAlpha = 0.85;
  ctx.beginPath();
  for (let e = 0; e + 1 < edges.length; e += 2) {
    const a = kp[edges[e] as number];
    const b = kp[edges[e + 1] as number];
    if (!a || !b || a[2] < KEYPOINT_MIN_CONFIDENCE || b[2] < KEYPOINT_MIN_CONFIDENCE) continue;
    ctx.moveTo(m.ox + a[0] * m.sx, m.oy + a[1] * m.sy);
    ctx.lineTo(m.ox + b[0] * m.sx, m.oy + b[1] * m.sy);
  }
  ctx.stroke();
  ctx.globalAlpha = 1;
  ctx.fillStyle = color;
  for (const q of kp) {
    if (q[2] < KEYPOINT_MIN_CONFIDENCE) continue;
    ctx.beginPath();
    ctx.arc(m.ox + q[0] * m.sx, m.oy + q[1] * m.sy, 2 * d, 0, Math.PI * 2);
    ctx.fill();
  }

  const chipH = 15 * d;
  const above = r.y0 - chipH - 3 * d;
  chip(ctx, personLabel(p), r.x0, above >= 0 ? above : r.y1 + 3 * d, color, s, canvasWidth);
}

/** The corner chip's text: the variant, and the frame's latency when it is known. */
export function chipLabel(variant: string, latencyMs: number | null): string {
  return latencyMs === null ? variant : `${variant} · ${Math.round(latencyMs)} ms`;
}

/** Clear the canvas and draw `frame` (null: draw nothing), measured at `latencyMs` (null: unknown). */
export function drawPerceptionFrame(
  ctx: CanvasRenderingContext2D,
  frame: PerceptionFrame | null,
  latencyMs: number | null,
  edges: Int16Array,
  m: PixelMap,
  s: OverlayStyle,
): void {
  const { width, height } = ctx.canvas;
  ctx.clearRect(0, 0, width, height);
  if (!frame) return;
  ctx.font = `600 ${10 * s.dpr}px system-ui, -apple-system, 'Segoe UI', sans-serif`;
  ctx.textBaseline = 'middle';
  ctx.lineJoin = 'round';
  ctx.lineCap = 'round';
  if (frame.walker) drawObject(ctx, frame.walker, 'Walker', s.colors.walker, m, s, width);
  if (frame.robot) drawObject(ctx, frame.robot, 'Robot', s.colors.robot, m, s, width);
  for (const p of frame.people) drawPerson(ctx, p, edges, m, s, width);
  const pad = 6 * s.dpr;
  chip(ctx, chipLabel(s.variant, latencyMs), pad, pad, s.colors.ink, s, width);
}
