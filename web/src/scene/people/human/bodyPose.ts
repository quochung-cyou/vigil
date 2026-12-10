/**
 * Drawing a recorded BodyPose (code/crates/vigil-body) on a rig: the same
 * clips sampled at the recorded times and mixed with the recorded weights
 * exactly as vigil-body mixes them (layers in order; the first copied, each
 * next mixed in with t = w / (accumulated + w); below a total weight of 1
 * toward the rest pose), then the recorded bone overrides (inverse
 * kinematics) and the breathing. The ceiling camera renderer evaluates the
 * same record, so the 3D view and the camera show one body in one pose.
 *
 * Breathing is the files' `breath_chest` / `breath_abdomen` morph targets
 * (vigil-body `breath`): weight = excursion / (BREATH_REF_M × the figure's
 * stature scale), so the surface moves by the excursion in metres, at physical
 * size, as vigil-body applies them.
 *
 * Walk-clip times are recorded unwrapped (so frames interpolate linearly)
 * and wrapped here into the clip's key span. Nothing allocates per call.
 */
import {
  PropertyBinding,
  Quaternion,
  type AnimationClip,
  type Interpolant,
  type Mesh,
  type Object3D,
} from 'three';
import type { BodyPose } from '@/data/contract';
import { WALK_CLIPS, type ClipName } from './humanRig';

/**
 * Surface displacement of a weight-1 vertex at target weight 1, m:
 * vigil-body `breath::BREATH_REF_M` (the fixture test checks they agree).
 */
export const BREATH_REF_M = 0.01;
export const CHEST_TARGET = 'breath_chest';
export const ABDOMEN_TARGET = 'breath_abdomen';

/** three.js's array slerp on the Float32Array buffers it accepts (typed as number[]). */
const slerpFlat = (
  dst: Float32Array,
  dstOffset: number,
  a: Float32Array,
  aOffset: number,
  b: Float32Array,
  bOffset: number,
  t: number,
): void => {
  Quaternion.slerpFlat(
    dst as unknown as number[],
    dstOffset,
    a as unknown as number[],
    aOffset,
    b as unknown as number[],
    bOffset,
    t,
  );
};

const T = 0;
const R = 1;
const S = 2;

interface TrackBinding {
  node: number;
  prop: 0 | 1 | 2;
  interpolant: Interpolant;
}

interface ClipBinding {
  lo: number;
  hi: number;
  walk: boolean;
  tracks: TrackBinding[];
}

export interface BodyPoser {
  /** Pose the rig as recorded, breathing included. */
  apply(body: BodyPose): void;
  /** Set only the breathing: rib-cage and abdominal excursions, m, on a figure of `scale` (default 1). */
  breathe(chestM: number, abdomenM: number, scale?: number): void;
}

/** First and last key time over a clip's tracks, s. */
export function keySpan(clip: AnimationClip): [number, number] {
  let lo = Infinity;
  let hi = 0;
  for (const tr of clip.tracks) {
    const n = tr.times.length;
    if (n === 0) continue;
    lo = Math.min(lo, tr.times[0] ?? 0);
    hi = Math.max(hi, tr.times[n - 1] ?? 0);
  }
  return Number.isFinite(lo) ? [lo, hi] : [0, 0];
}

/** A looping clip's recorded time wrapped into its key span (vigil-body `clip_time`). */
export function wrapClipTime(time: number, lo: number, hi: number): number {
  const period = hi - lo;
  if (!(period > 0)) return lo;
  const u = (time - lo) % period;
  return lo + (u < 0 ? u + period : u);
}

export function createBodyPoser(root: Object3D, clips: readonly AnimationClip[]): BodyPoser {
  // Every node a clip animates, with its rest transform (the file's node TRS).
  const nodes: Object3D[] = [];
  const index = new Map<string, number>();
  const nodeIndex = (name: string): number => {
    const known = index.get(name);
    if (known !== undefined) return known;
    const o = root.getObjectByName(name);
    if (!o) throw new Error(`body pose: node ${name} not in the rig`);
    index.set(name, nodes.length);
    nodes.push(o);
    return nodes.length - 1;
  };
  const bindings = new Map<string, ClipBinding>();
  for (const clip of clips) {
    const [lo, hi] = keySpan(clip);
    const tracks: TrackBinding[] = [];
    for (const track of clip.tracks) {
      const parsed = PropertyBinding.parseTrackName(track.name);
      const prop =
        parsed.propertyName === 'position'
          ? T
          : parsed.propertyName === 'quaternion'
            ? R
            : parsed.propertyName === 'scale'
              ? S
              : null;
      if (prop === null) continue;
      tracks.push({
        node: nodeIndex(parsed.nodeName),
        prop,
        interpolant: track.createInterpolant(),
      });
    }
    bindings.set(clip.name, { lo, hi, walk: WALK_CLIPS.has(clip.name as ClipName), tracks });
  }
  // Every mesh of the rig (all levels of detail) that carries the breathing targets.
  const breathing: { mesh: Mesh; chest: number; abdomen: number }[] = [];
  root.traverse((o) => {
    const mesh = o as Mesh;
    const dict = mesh.isMesh ? mesh.morphTargetDictionary : undefined;
    const chest = dict?.[CHEST_TARGET];
    const abdomen = dict?.[ABDOMEN_TARGET];
    if (chest !== undefined && abdomen !== undefined && mesh.morphTargetInfluences)
      breathing.push({ mesh, chest, abdomen });
  });
  const breathe = (chestM: number, abdomenM: number, scale = 1) => {
    const k = 1 / (BREATH_REF_M * scale);
    for (const b of breathing) {
      const w = b.mesh.morphTargetInfluences;
      if (!w) continue;
      w[b.chest] = chestM * k;
      w[b.abdomen] = abdomenM * k;
    }
  };
  const n = nodes.length;
  const restT = new Float32Array(n * 3);
  const restR = new Float32Array(n * 4);
  const restS = new Float32Array(n * 3);
  nodes.forEach((o, i) => {
    o.position.toArray(restT, i * 3);
    o.quaternion.toArray(restR, i * 4);
    o.scale.toArray(restS, i * 3);
  });
  const accT = new Float32Array(n * 3);
  const accR = new Float32Array(n * 4);
  const accS = new Float32Array(n * 3);
  const wT = new Float32Array(n);
  const wR = new Float32Array(n);
  const wS = new Float32Array(n);
  const one = new Float32Array(4);

  const lerpInto = (
    acc: Float32Array,
    off: number,
    src: ArrayLike<number>,
    srcOff: number,
    t: number,
  ) => {
    for (let k = 0; k < 3; k += 1) {
      const a = acc[off + k] ?? 0;
      acc[off + k] = a + ((src[srcOff + k] ?? 0) - a) * t;
    }
  };

  const accumulate = (prop: 0 | 1 | 2, node: number, value: ArrayLike<number>, w: number) => {
    const weights = prop === T ? wT : prop === R ? wR : wS;
    const cum = weights[node] ?? 0;
    if (prop === R) {
      const off = node * 4;
      if (cum === 0) for (let k = 0; k < 4; k += 1) accR[off + k] = value[k] ?? 0;
      else {
        for (let k = 0; k < 4; k += 1) one[k] = value[k] ?? 0;
        slerpFlat(accR, off, accR, off, one, 0, w / (cum + w));
      }
    } else {
      const acc = prop === T ? accT : accS;
      const off = node * 3;
      if (cum === 0) for (let k = 0; k < 3; k += 1) acc[off + k] = value[k] ?? 0;
      else lerpInto(acc, off, value, 0, w / (cum + w));
    }
    weights[node] = cum + w;
  };

  return {
    breathe,
    apply(body) {
      wT.fill(0);
      wR.fill(0);
      wS.fill(0);
      for (const layer of body.layers) {
        const b = bindings.get(layer.clip);
        if (!b) throw new Error(`body pose: unknown clip ${layer.clip}`);
        const w = layer.weight;
        if (!(w > 0)) continue;
        const time = b.walk ? wrapClipTime(layer.timeS, b.lo, b.hi) : layer.timeS;
        for (const tr of b.tracks)
          accumulate(tr.prop, tr.node, tr.interpolant.evaluate(time) as ArrayLike<number>, w);
      }
      for (let i = 0; i < n; i += 1) {
        const o = nodes[i];
        if (!o) continue;
        const t = wT[i] ?? 0;
        if (t === 0) for (let k = 0; k < 3; k += 1) accT[i * 3 + k] = restT[i * 3 + k] ?? 0;
        else if (t < 1) lerpInto(accT, i * 3, restT, i * 3, 1 - t);
        const r = wR[i] ?? 0;
        if (r === 0) for (let k = 0; k < 4; k += 1) accR[i * 4 + k] = restR[i * 4 + k] ?? 0;
        else if (r < 1) slerpFlat(accR, i * 4, accR, i * 4, restR, i * 4, 1 - r);
        const s = wS[i] ?? 0;
        if (s === 0) for (let k = 0; k < 3; k += 1) accS[i * 3 + k] = restS[i * 3 + k] ?? 0;
        else if (s < 1) lerpInto(accS, i * 3, restS, i * 3, 1 - s);
        o.position.fromArray(accT, i * 3);
        o.quaternion.fromArray(accR, i * 4);
        o.scale.fromArray(accS, i * 3);
      }
      for (const ov of body.overrides ?? []) {
        const i = index.get(ov.bone);
        const o = i === undefined ? root.getObjectByName(ov.bone) : nodes[i];
        if (!o) throw new Error(`body pose: unknown bone ${ov.bone}`);
        o.quaternion.fromArray(ov.rotation);
      }
      breathe(body.breathChestM, body.breathAbdomenM, body.scale);
    },
  };
}
