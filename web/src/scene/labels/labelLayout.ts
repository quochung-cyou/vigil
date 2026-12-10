/**
 * Collision-free placement of 3D labels on screen (pure, allocation-free).
 *
 * Each label has an anchor (its projected world point, pixels), a size and a
 * priority. Labels are placed in priority order (high first, then by input
 * order); each tries the slots around its anchor, at the end of a short
 * leader line, and takes the first slot that overlaps no label already
 * placed and stays inside the viewport (minus the panel insets). A label with
 * no free slot is hidden, unless it is pinned (it then takes its first slot,
 * on top). So labels never pile up: the least important ones give way.
 *
 * The caller owns all arrays (filled once and reused every frame):
 *  - in:  `anchorX`, `anchorY`, `width`, `height`, `priority`, `pinned`, `active`
 *         (active = in front of the camera and inside the viewport);
 *  - out: `x`, `y` (top-left of the label box), `slot` (-1 = hidden).
 */

/** Slot directions around the anchor: up-right, up-left, down-right, down-left, right, left. */
export const LABEL_SLOTS: readonly (readonly [number, number])[] = [
  [1, -1],
  [-1, -1],
  [1, 1],
  [-1, 1],
  [1, 0],
  [-1, 0],
];

export interface LabelArrays {
  anchorX: Float64Array;
  anchorY: Float64Array;
  width: Float64Array;
  height: Float64Array;
  priority: Float64Array;
  pinned: Uint8Array;
  active: Uint8Array;
  x: Float64Array;
  y: Float64Array;
  slot: Int8Array;
  /** Scratch: placement order (indices), filled by placeLabels. */
  order: Int32Array;
}

export function labelArrays(capacity: number): LabelArrays {
  return {
    anchorX: new Float64Array(capacity),
    anchorY: new Float64Array(capacity),
    width: new Float64Array(capacity),
    height: new Float64Array(capacity),
    priority: new Float64Array(capacity),
    pinned: new Uint8Array(capacity),
    active: new Uint8Array(capacity),
    x: new Float64Array(capacity),
    y: new Float64Array(capacity),
    slot: new Int8Array(capacity),
    order: new Int32Array(capacity),
  };
}

export interface LabelViewport {
  width: number;
  height: number;
  /** Panels: labels stay out of these screen margins. */
  insetTop: number;
  insetRight: number;
  insetBottom: number;
  insetLeft: number;
  /** Leader length (pixels) from the anchor to the label box corner. */
  leader: number;
  /** Gap kept between label boxes (pixels). */
  gap: number;
}

function overlapsPlaced(a: LabelArrays, i: number, x: number, y: number, n: number, gap: number) {
  const w = a.width[i] ?? 0;
  const h = a.height[i] ?? 0;
  for (let k = 0; k < n; k++) {
    const j = a.order[k] ?? 0;
    if ((a.slot[j] ?? 0) < 0) continue;
    const xj = a.x[j] ?? 0;
    const yj = a.y[j] ?? 0;
    if (
      x < xj + (a.width[j] ?? 0) + gap &&
      x + w + gap > xj &&
      y < yj + (a.height[j] ?? 0) + gap &&
      y + h + gap > yj
    ) {
      return true;
    }
  }
  return false;
}

// Scratch result of slotBox (no per-call allocation: placeLabels runs every frame).
let boxX = 0;
let boxY = 0;

/** Box position for slot `s` of label i (top-left), at the end of the leader, into boxX/boxY. */
function slotBox(a: LabelArrays, i: number, s: number, leader: number): void {
  const dir = LABEL_SLOTS[s] ?? LABEL_SLOTS[0] ?? ([0, 0] as const);
  const dx = dir[0];
  const dy = dir[1];
  const w = a.width[i] ?? 0;
  const h = a.height[i] ?? 0;
  const ax = (a.anchorX[i] ?? 0) + dx * leader;
  const ay = (a.anchorY[i] ?? 0) + dy * leader;
  boxX = dx > 0 ? ax : dx < 0 ? ax - w : ax - w / 2;
  boxY = dy > 0 ? ay : dy < 0 ? ay - h : ay - h / 2;
}

/** Places labels 0..count-1 in place. Returns how many are shown. */
export function placeLabels(a: LabelArrays, count: number, v: LabelViewport): number {
  // Order: active labels by descending priority, ties by index (stable insertion sort; n is small).
  let n = 0;
  for (let i = 0; i < count; i++) {
    a.slot[i] = -1;
    if (!a.active[i]) continue;
    let k = n;
    while (k > 0) {
      const prev = a.order[k - 1] ?? 0;
      if ((a.priority[prev] ?? 0) >= (a.priority[i] ?? 0)) break;
      a.order[k] = prev;
      k--;
    }
    a.order[k] = i;
    n++;
  }
  const minX = v.insetLeft;
  const maxX = v.width - v.insetRight;
  const minY = v.insetTop;
  const maxY = v.height - v.insetBottom;
  let shown = 0;
  for (let k = 0; k < n; k++) {
    const i = a.order[k] ?? 0;
    for (let s = 0; s < LABEL_SLOTS.length; s++) {
      slotBox(a, i, s, v.leader);
      const x = boxX;
      const y = boxY;
      const inside =
        x >= minX && y >= minY && x + (a.width[i] ?? 0) <= maxX && y + (a.height[i] ?? 0) <= maxY;
      if (inside && !overlapsPlaced(a, i, x, y, k, v.gap)) {
        a.x[i] = x;
        a.y[i] = y;
        a.slot[i] = s;
        break;
      }
    }
    if ((a.slot[i] ?? 0) < 0 && a.pinned[i]) {
      slotBox(a, i, 0, v.leader);
      a.x[i] = boxX;
      a.y[i] = boxY;
      a.slot[i] = 0;
    }
    if ((a.slot[i] ?? 0) >= 0) shown++;
  }
  return shown;
}
