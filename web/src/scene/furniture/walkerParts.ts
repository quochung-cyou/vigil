/**
 * The walking aid's geometry, the same walker the IR renderer draws.
 *
 * The one definition is `walker_parts` in code/crates/vigil-optics/src/furniture.rs.
 * `vigil_walker_spec` writes its constants and reference cases to walkerSpec.json;
 * these functions repeat its formulas for any footprint and walkerParts.test.ts
 * checks them against those cases, so a person pushing the walker holds the
 * grips in the camera image and in the 3D view alike.
 *
 * Frames:
 * - walker local (the spec's): x forward, away from its user who stands at −x;
 *   y left; z up. sizeM = [length along the heading, width across, height].
 * - canonical model frame (every furniture model, see orientation.ts): x across,
 *   y front→back with the front at −y, z up. A walker's front is its heading,
 *   so FurnitureItem hands the model w = sizeM[1] (across) and d = sizeM[0]
 *   (along), and canonical = (local y, −local x, z).
 */
import type { Vec3 } from '@/lib/vec';
import spec from './walkerSpec.json';

export type WalkerPartKind = 'frame' | 'grip' | 'wheel';

/** A round bar from `a` to `b` of radius `r` (grips are capsules, the rest cylinders). */
export interface WalkerPart {
  readonly kind: WalkerPartKind;
  readonly a: Vec3;
  readonly b: Vec3;
  readonly r: number;
}

const C = spec.constants;

/** The walker's parts in its local frame, in the renderer's order, for a footprint `len` × `wid` × `h`. */
export function walkerPartsLocal(len: number, wid: number, h: number): WalkerPart[] {
  const x = len / 2 - C.tubeRadiusM;
  const y = wid / 2 - C.tubeRadiusM;
  const r = C.tubeRadiusM;
  const rail = h - C.railDropM;
  const halfWheel = C.wheelWidthM / 2;
  const parts: WalkerPart[] = [];
  for (const s of [-y, y]) {
    parts.push({ kind: 'frame', a: [x, s, 2 * C.wheelRadiusM], b: [x, s, rail], r });
    parts.push({ kind: 'frame', a: [-x, s, 0], b: [-x, s, h], r });
    parts.push({ kind: 'frame', a: [-x, s, rail], b: [x, s, rail], r });
    parts.push({ kind: 'frame', a: [-x, s, C.lowRailM], b: [x, s, C.lowRailM], r });
    parts.push({ kind: 'grip', a: [-x, s, h], b: [-x + C.gripLengthM, s, h], r: C.gripRadiusM });
    parts.push({
      kind: 'wheel',
      a: [x, s - halfWheel, C.wheelRadiusM],
      b: [x, s + halfWheel, C.wheelRadiusM],
      r: C.wheelRadiusM,
    });
  }
  parts.push({ kind: 'frame', a: [x, -y, C.crossBarM], b: [x, y, C.crossBarM], r });
  return parts;
}

/** Grip centres in the local frame, (left = +y, right = −y), as the posing code uses them. */
export function walkerGripsLocal(len: number, wid: number, h: number): [Vec3, Vec3] {
  const x = len / 2 - C.tubeRadiusM;
  const y = wid / 2 - C.tubeRadiusM;
  const gx = -x + C.gripLengthM / 2;
  return [
    [gx, y, h],
    [gx, -y, h],
  ];
}

/** A local-frame point in the canonical model frame. */
export function localToCanonical(p: Vec3): Vec3 {
  return [p[1], -p[0], p[2]];
}

/** The parts in the canonical model frame, for a model drawn with `w` across, `d` along. */
export function walkerPartsCanonical(w: number, d: number, h: number): WalkerPart[] {
  return walkerPartsLocal(d, w, h).map((p) => ({
    ...p,
    a: localToCanonical(p.a),
    b: localToCanonical(p.b),
  }));
}
