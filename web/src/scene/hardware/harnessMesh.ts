/**
 * The harness as one mesh: every cable swept at its real cross-section along
 * its route (a round cable as a tube of its outer diameter, a flat cable as
 * its ribbon, width across and thickness up), rewritten in place when the
 * neck or the explode moves. Fixed capacity per cable (its route's point
 * count), so nothing allocates while it runs; the frames are carried along
 * each route by parallel transport, so a tube never twists.
 */
import { BufferAttribute, BufferGeometry, Color, DynamicDrawUsage } from 'three';
import type { AsmCable } from '@/data/contract';

/** Sides of a round cable's tube [D: smooth at the sizes the page shows]. */
export const ROUND_SIDES = 8;

export interface CableSpan {
  /** First vertex, ring size (vertices per route point) and capacity (route points). */
  vStart: number;
  ring: number;
  capacity: number;
  /** First triangle and triangle count. */
  tStart: number;
  tCount: number;
  /** Half-extents of the section: [across, up] (equal for a round cable). */
  half: [number, number];
  round: boolean;
}

export function sectionHalf(c: AsmCable): [number, number] {
  return c.section.type === 'round'
    ? [c.section.diameterM / 2, c.section.diameterM / 2]
    : [c.section.widthM / 2, c.section.thicknessM / 2];
}

export class HarnessGeometry {
  readonly geometry = new BufferGeometry();
  readonly spans: CableSpan[];
  private readonly pos: Float32Array;
  private readonly nrm: Float32Array;
  private readonly col: Float32Array;
  private readonly base: Float32Array;
  private readonly frameN = new Float32Array(3);
  private readonly cosT: Float32Array;
  private readonly sinT: Float32Array;

  constructor(cables: readonly AsmCable[]) {
    let v = 0;
    let t = 0;
    this.spans = cables.map((c) => {
      const round = c.section.type === 'round';
      const ring = round ? ROUND_SIDES : 4;
      const capacity = Math.max(2, c.route.length);
      const span: CableSpan = {
        vStart: v,
        ring,
        capacity,
        tStart: t,
        tCount: (capacity - 1) * ring * 2,
        half: sectionHalf(c),
        round,
      };
      v += capacity * ring;
      t += span.tCount;
      return span;
    });
    this.pos = new Float32Array(v * 3);
    this.nrm = new Float32Array(v * 3);
    this.col = new Float32Array(v * 3);
    this.base = new Float32Array(cables.length * 3);
    const index = new Uint32Array(t * 3);
    let k = 0;
    for (const s of this.spans) {
      for (let i = 0; i < s.capacity - 1; i++) {
        for (let j = 0; j < s.ring; j++) {
          const a = s.vStart + i * s.ring + j;
          const b = s.vStart + i * s.ring + ((j + 1) % s.ring);
          const c2 = a + s.ring;
          const d = b + s.ring;
          index[k++] = a;
          index[k++] = c2;
          index[k++] = b;
          index[k++] = b;
          index[k++] = c2;
          index[k++] = d;
        }
      }
    }
    // A flat ribbon's four corners; a tube's ring of sides.
    this.cosT = new Float32Array(ROUND_SIDES);
    this.sinT = new Float32Array(ROUND_SIDES);
    for (let j = 0; j < ROUND_SIDES; j++) {
      this.cosT[j] = Math.cos((2 * Math.PI * j) / ROUND_SIDES);
      this.sinT[j] = Math.sin((2 * Math.PI * j) / ROUND_SIDES);
    }
    const colour = new Color();
    cables.forEach((c, i) => {
      colour.set(c.colour);
      this.base[i * 3] = colour.r;
      this.base[i * 3 + 1] = colour.g;
      this.base[i * 3 + 2] = colour.b;
    });
    const p = new BufferAttribute(this.pos, 3);
    p.setUsage(DynamicDrawUsage);
    const n = new BufferAttribute(this.nrm, 3);
    n.setUsage(DynamicDrawUsage);
    this.geometry.setAttribute('position', p);
    this.geometry.setAttribute('normal', n);
    this.geometry.setAttribute('color', new BufferAttribute(this.col, 3));
    this.geometry.setIndex(new BufferAttribute(index, 1));
    this.setDim(() => false);
  }

  /** Which cable a triangle belongs to (a raycast's faceIndex), or -1. */
  cableAt(triangle: number): number {
    let lo = 0;
    let hi = this.spans.length - 1;
    while (lo <= hi) {
      const mid = (lo + hi) >> 1;
      const s = this.spans[mid];
      if (!s) return -1;
      if (triangle < s.tStart) hi = mid - 1;
      else if (triangle >= s.tStart + s.tCount) lo = mid + 1;
      else return mid;
    }
    return -1;
  }

  /** Dim every cable `dim` says (the ones unrelated to the highlighted part). */
  setDim(dim: (i: number) => boolean): void {
    this.spans.forEach((s, i) => {
      const f = dim(i) ? 0.22 : 1;
      const r = (this.base[i * 3] ?? 1) * f;
      const g = (this.base[i * 3 + 1] ?? 1) * f;
      const b = (this.base[i * 3 + 2] ?? 1) * f;
      for (let v = s.vStart; v < s.vStart + s.capacity * s.ring; v++) {
        this.col[v * 3] = r;
        this.col[v * 3 + 1] = g;
        this.col[v * 3 + 2] = b;
      }
    });
    const c = this.geometry.getAttribute('color');
    c.needsUpdate = true;
  }

  /**
   * Sweep cable `i` along `pts` (n xyz points). Points past n repeat the last
   * ring (zero-area triangles), so a shorter route needs no new buffers.
   */
  write(i: number, pts: Float32Array, n: number): void {
    const s = this.spans[i];
    if (!s || n < 2) return;
    const m = Math.min(n, s.capacity);
    const fn = this.frameN;
    let tx = 0;
    let ty = 0;
    let tz = 0;
    for (let k = 0; k < s.capacity; k++) {
      const kk = Math.min(k, m - 1);
      const a = Math.max(0, kk - 1);
      const b = Math.min(m - 1, kk + 1);
      let dx = (pts[b * 3] ?? 0) - (pts[a * 3] ?? 0);
      let dy = (pts[b * 3 + 1] ?? 0) - (pts[a * 3 + 1] ?? 0);
      let dz = (pts[b * 3 + 2] ?? 0) - (pts[a * 3 + 2] ?? 0);
      const l = Math.hypot(dx, dy, dz) || 1;
      dx /= l;
      dy /= l;
      dz /= l;
      if (k === 0) {
        // The normal as near "up" (+z) as the tangent allows; x when the cable runs vertical.
        const ux = Math.abs(dz) < 0.9 ? 0 : 1;
        const uz = Math.abs(dz) < 0.9 ? 1 : 0;
        const d = ux * dx + uz * dz;
        fn[0] = ux - d * dx;
        fn[1] = -d * dy;
        fn[2] = uz - d * dz;
      } else if (kk < m) {
        transport(fn, tx, ty, tz, dx, dy, dz);
      }
      // Re-orthonormalise against the tangent.
      const dn = (fn[0] ?? 0) * dx + (fn[1] ?? 0) * dy + (fn[2] ?? 0) * dz;
      let nx = (fn[0] ?? 0) - dn * dx;
      let ny = (fn[1] ?? 0) - dn * dy;
      let nz = (fn[2] ?? 0) - dn * dz;
      const nl = Math.hypot(nx, ny, nz) || 1;
      nx /= nl;
      ny /= nl;
      nz /= nl;
      fn[0] = nx;
      fn[1] = ny;
      fn[2] = nz;
      tx = dx;
      ty = dy;
      tz = dz;
      const bx = dy * nz - dz * ny;
      const by = dz * nx - dx * nz;
      const bz = dx * ny - dy * nx;
      const px = pts[kk * 3] ?? 0;
      const py = pts[kk * 3 + 1] ?? 0;
      const pz = pts[kk * 3 + 2] ?? 0;
      for (let j = 0; j < s.ring; j++) {
        let ca: number;
        let cb: number;
        let na: number;
        let nb: number;
        if (s.round) {
          na = this.cosT[j] ?? 0;
          nb = this.sinT[j] ?? 0;
          ca = na * s.half[0];
          cb = nb * s.half[0];
        } else {
          // Corners (across, up): (+,+) (−,+) (−,−) (+,−); normals up or down.
          const sa = j === 0 || j === 3 ? 1 : -1;
          const su = j < 2 ? 1 : -1;
          ca = sa * s.half[0];
          cb = su * s.half[1];
          na = 0;
          nb = su;
        }
        // across = binormal (horizontal where it can be), up = normal.
        const v = (s.vStart + k * s.ring + j) * 3;
        this.pos[v] = px + bx * ca + nx * cb;
        this.pos[v + 1] = py + by * ca + ny * cb;
        this.pos[v + 2] = pz + bz * ca + nz * cb;
        this.nrm[v] = bx * na + nx * nb;
        this.nrm[v + 1] = by * na + ny * nb;
        this.nrm[v + 2] = bz * na + nz * nb;
      }
    }
  }

  /** Mark the rewritten buffers for upload. */
  commit(): void {
    this.geometry.getAttribute('position').needsUpdate = true;
    this.geometry.getAttribute('normal').needsUpdate = true;
    this.geometry.computeBoundingSphere();
  }

  dispose(): void {
    this.geometry.dispose();
  }
}

/** Rotate `v` in place by the rotation taking unit (ax, ay, az) onto unit (bx, by, bz) (Rodrigues). */
function transport(
  v: Float32Array,
  ax: number,
  ay: number,
  az: number,
  bx: number,
  by: number,
  bz: number,
): void {
  let kx = ay * bz - az * by;
  let ky = az * bx - ax * bz;
  let kz = ax * by - ay * bx;
  const s = Math.hypot(kx, ky, kz);
  if (s < 1e-9) return;
  const c = Math.max(-1, Math.min(1, ax * bx + ay * by + az * bz));
  kx /= s;
  ky /= s;
  kz /= s;
  const vx = v[0] ?? 0;
  const vy = v[1] ?? 0;
  const vz = v[2] ?? 0;
  const kv = kx * vx + ky * vy + kz * vz;
  v[0] = vx * c + (ky * vz - kz * vy) * s + kx * kv * (1 - c);
  v[1] = vy * c + (kz * vx - kx * vz) * s + ky * kv * (1 - c);
  v[2] = vz * c + (kx * vy - ky * vx) * s + kz * kv * (1 - c);
}
