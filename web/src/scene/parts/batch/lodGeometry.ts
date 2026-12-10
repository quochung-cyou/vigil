/**
 * Lower-detail versions of the curved geometries the models are built from,
 * for distance level of detail. Each is the same three.js geometry class
 * rebuilt from its own `parameters` with fewer segments: the same shape,
 * size and placement, just fewer facets, so nothing is guessed or
 * approximated by a different shape. Flat geometry (boxes, planes, shapes)
 * has nothing to reduce and is kept as it is.
 *
 * Level 1 (MID) is for a view where a 10 cm detail spans roughly 5-12 px;
 * level 2 (FAR) for whole-floor views where it spans a few pixels.
 * Segment counts per level are below; at those sizes the reduced facets are
 * smaller than the pixels they cover.
 */
import {
  CylinderGeometry,
  ExtrudeGeometry,
  LatheGeometry,
  SphereGeometry,
  TorusGeometry,
  Vector3,
  type BufferGeometry,
  type ExtrudeGeometryOptions,
  type Shape,
  type Vector2,
} from 'three';
import { toCreasedNormals } from 'three/examples/jsm/utils/BufferGeometryUtils.js';

export type DetailLevel = 0 | 1 | 2;

/** Segment counts per reduced level [D]. */
export const LEVEL_SEGMENTS: Record<1 | 2, {
  cylinderRadial: number;
  sphereWidth: number;
  sphereHeight: number;
  torusRadial: number;
  torusTubular: number;
  latheSegments: number;
  extrudeBevel: number;
  extrudeCurve: number;
}> = {
  1: {
    cylinderRadial: 10,
    sphereWidth: 10,
    sphereHeight: 7,
    torusRadial: 6,
    torusTubular: 16,
    latheSegments: 10,
    extrudeBevel: 2,
    extrudeCurve: 1,
  },
  2: {
    cylinderRadial: 6,
    sphereWidth: 6,
    sphereHeight: 4,
    torusRadial: 4,
    torusTubular: 10,
    latheSegments: 6,
    extrudeBevel: 1,
    extrudeCurve: 1,
  },
};

/** drei's RoundedBox crease angle, re-applied to a rebuilt rounded box. */
const ROUNDED_BOX_CREASE = 0.4;

const fewer = (current: number, target: number) => Math.min(current, target);

/**
 * The geometry rebuilt at `level`, or null when there is nothing to reduce
 * (flat geometry, an unknown type, or already at or below the level's counts).
 */
export function reducedGeometry(source: BufferGeometry, level: 1 | 2): BufferGeometry | null {
  const s = LEVEL_SEGMENTS[level];
  const p = (source as BufferGeometry & { parameters?: Record<string, unknown> }).parameters;
  if (!p) return null;
  switch (source.type) {
    case 'CylinderGeometry': {
      const radial = p.radialSegments as number;
      if (radial <= s.cylinderRadial) return null;
      return new CylinderGeometry(
        p.radiusTop as number,
        p.radiusBottom as number,
        p.height as number,
        fewer(radial, s.cylinderRadial),
        1,
        p.openEnded as boolean,
        p.thetaStart as number,
        p.thetaLength as number,
      );
    }
    case 'SphereGeometry': {
      const w = p.widthSegments as number;
      const h = p.heightSegments as number;
      if (w <= s.sphereWidth && h <= s.sphereHeight) return null;
      return new SphereGeometry(
        p.radius as number,
        fewer(w, s.sphereWidth),
        fewer(h, s.sphereHeight),
        p.phiStart as number,
        p.phiLength as number,
        p.thetaStart as number,
        p.thetaLength as number,
      );
    }
    case 'TorusGeometry': {
      const radial = p.radialSegments as number;
      const tubular = p.tubularSegments as number;
      if (radial <= s.torusRadial && tubular <= s.torusTubular) return null;
      return new TorusGeometry(
        p.radius as number,
        p.tube as number,
        fewer(radial, s.torusRadial),
        fewer(tubular, s.torusTubular),
        p.arc as number,
      );
    }
    case 'LatheGeometry': {
      const segments = p.segments as number;
      if (segments <= s.latheSegments) return null;
      return new LatheGeometry(
        p.points as Vector2[],
        fewer(segments, s.latheSegments),
        p.phiStart as number,
        p.phiLength as number,
      );
    }
    case 'ExtrudeGeometry':
      return reducedExtrude(source, p, s.extrudeBevel, s.extrudeCurve);
    default:
      return null;
  }
}

/**
 * An extrusion (drei RoundedBox) rebuilt with fewer bevel and curve segments,
 * moved so its bounding box sits where the source's does (RoundedBox centres
 * its geometry), with the same creased normals when the source is non-indexed.
 */
function reducedExtrude(
  source: BufferGeometry,
  p: Record<string, unknown>,
  bevel: number,
  curve: number,
): BufferGeometry | null {
  const options = (p.options ?? {}) as ExtrudeGeometryOptions;
  const currentBevel = options.bevelSegments ?? 3;
  const currentCurve = options.curveSegments ?? 12;
  if (currentBevel <= bevel && currentCurve <= curve) return null;
  const g = new ExtrudeGeometry(p.shapes as Shape | Shape[], {
    ...options,
    bevelSegments: fewer(currentBevel, bevel),
    curveSegments: fewer(currentCurve, curve),
  });
  source.computeBoundingBox();
  g.computeBoundingBox();
  const want = source.boundingBox?.getCenter(new Vector3()) ?? new Vector3();
  const have = g.boundingBox?.getCenter(new Vector3()) ?? new Vector3();
  g.translate(want.x - have.x, want.y - have.y, want.z - have.z);
  return source.index ? g : toCreasedNormals(g, ROUNDED_BOX_CREASE);
}

/**
 * A per-build cache of reduced geometries keyed by source geometry and level,
 * so a shared unit geometry is reduced once. `dispose` frees what it built.
 */
export class ReducedGeometryCache {
  private readonly built = new Map<string, BufferGeometry | null>();

  get(source: BufferGeometry, level: DetailLevel): BufferGeometry {
    if (level === 0) return source;
    const key = `${source.uuid}:${level}`;
    let g = this.built.get(key);
    if (g === undefined) {
      g = reducedGeometry(source, level);
      this.built.set(key, g);
    }
    return g ?? source;
  }

  dispose(): void {
    for (const g of this.built.values()) g?.dispose();
    this.built.clear();
  }
}
