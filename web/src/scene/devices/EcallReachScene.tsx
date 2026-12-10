/**
 * E-Call reach over the wing: the full-wave path gain of the pendant link as a heat map on the
 * floor (dB above the receiver's sensitivity, best receiver of the site, each at the worse of its
 * two polarisations and of the interior-door sets, worst fade in each 10 cm cell), the wing's
 * walls cut away at 0.6 m, and the receivers as pins.
 *
 * All heights' textures are built once; changing the height only swaps the material's map (same
 * program, no recompile). Hover reads the cell under the pointer from the floor's UV.
 */
import { useEffect, useMemo } from 'react';
import type { ThreeEvent } from '@react-three/fiber';
import {
  BoxGeometry,
  BufferAttribute,
  BufferGeometry,
  CylinderGeometry,
  DataTexture,
  NearestFilter,
  RGBAFormat,
  SRGBColorSpace,
  UnsignedByteType,
} from 'three';
import { mergeGeometries } from 'three/examples/jsm/utils/BufferGeometryUtils.js';
import type { Domain } from '@/charts/scale';
import type { EcallField } from '@/data/devices/devicesEvidence';
import { FLOOR_ROTATION, toScene, toSceneVec } from '@/scene/coords';
import { marginColor } from './marginRamp';

export interface ReachHover {
  marginDb: number;
  apartment: string;
  x: number;
  y: number;
}

/** Wall cut-away height [D]: low enough to see the floor from an oblique view. */
export const WALL_CUT_M = 0.6;
const WALL_THICKNESS_M = 0.12;
const WALL_GREY = { concrete: [0.42, 0.42, 0.4], plasterboard: [0.62, 0.62, 0.6] } as const;
const PIN_COLOR = '#f0a43c';
/** Pin sizes [D]: display markers, not to scale (a 0.16 m head is ~2 px across the 32 m wing). */
const PIN_HEAD_RADIUS_M = 0.45;
const PIN_STEM_RADIUS_M = 0.08;

function fieldTextures(field: EcallField, domain: Domain): DataTexture[] {
  const { nx, ny } = field.meta;
  return field.marginDb.map((m) => {
    const data = new Uint8Array(nx * ny * 4);
    for (let c = 0; c < nx * ny; c++) {
      const v = m[c] ?? Number.NaN;
      if (Number.isNaN(v)) continue; // alpha 0: no data
      marginColor(v, domain, data, 4 * c);
      data[4 * c + 3] = 255;
    }
    const t = new DataTexture(data, nx, ny, RGBAFormat, UnsignedByteType);
    t.colorSpace = SRGBColorSpace;
    t.magFilter = NearestFilter;
    t.minFilter = NearestFilter;
    t.needsUpdate = true;
    return t;
  });
}

function wallGeometry(field: EcallField): BufferGeometry {
  const parts = field.meta.walls.map((w) => {
    const dx = w.b[0] - w.a[0];
    const dy = w.b[1] - w.a[1];
    const len = Math.hypot(dx, dy);
    const g = new BoxGeometry(len, WALL_CUT_M, WALL_THICKNESS_M);
    g.rotateY(Math.atan2(dy, dx));
    const [x, y, z] = toScene([(w.a[0] + w.b[0]) / 2, (w.a[1] + w.b[1]) / 2], WALL_CUT_M / 2);
    g.translate(x, y, z);
    const grey = w.material === 'plasterboard' ? WALL_GREY.plasterboard : WALL_GREY.concrete;
    const n = g.getAttribute('position').count;
    const col = new Float32Array(n * 3);
    for (let i = 0; i < n; i++) col.set(grey, 3 * i);
    g.setAttribute('color', new BufferAttribute(col, 3));
    return g;
  });
  const merged = mergeGeometries(parts) ?? new BufferGeometry();
  parts.forEach((p) => p.dispose());
  return merged;
}

function pinGeometry(field: EcallField): BufferGeometry {
  const parts = field.meta.receivers.flatMap((r) => {
    const [x, y, z] = toSceneVec(r.positionM);
    const stem = new CylinderGeometry(PIN_STEM_RADIUS_M, PIN_STEM_RADIUS_M, y, 8);
    stem.translate(x, y / 2, z);
    const head = new CylinderGeometry(PIN_HEAD_RADIUS_M, PIN_HEAD_RADIUS_M, 0.2, 24);
    head.translate(x, y, z);
    return [stem, head];
  });
  const merged = mergeGeometries(parts) ?? new BufferGeometry();
  parts.forEach((p) => p.dispose());
  return merged;
}

export interface EcallReachSceneProps {
  field: EcallField;
  /** The colour scale's ends, dB above sensitivity (marginDomain). */
  domain: Domain;
  heightIndex: number;
  onHover: (h: ReachHover | null) => void;
}

export function EcallReachScene({ field, domain, heightIndex, onHover }: EcallReachSceneProps) {
  const textures = useMemo(() => fieldTextures(field, domain), [field, domain]);
  const walls = useMemo(() => wallGeometry(field), [field]);
  const pins = useMemo(() => pinGeometry(field), [field]);
  useEffect(
    () => () => {
      textures.forEach((t) => t.dispose());
      walls.dispose();
      pins.dispose();
    },
    [textures, walls, pins],
  );
  const { nx, ny, dxM, originM } = field.meta;
  const w = nx * dxM;
  const d = ny * dxM;
  const centre = toScene([originM[0] + w / 2, originM[1] + d / 2], 0.005);

  const onMove = (e: ThreeEvent<PointerEvent>) => {
    if (!e.uv) return;
    const i = Math.min(nx - 1, Math.floor(e.uv.x * nx));
    const j = Math.min(ny - 1, Math.floor(e.uv.y * ny));
    const c = j * nx + i;
    const m = field.marginDb[heightIndex]?.[c];
    const s = field.serving[heightIndex]?.[c];
    if (m === undefined || Number.isNaN(m) || s === undefined) return onHover(null);
    onHover({
      marginDb: m,
      apartment: field.meta.receivers[s]?.apartment ?? '?',
      x: originM[0] + (i + 0.5) * dxM,
      y: originM[1] + (j + 0.5) * dxM,
    });
  };

  return (
    <group>
      <hemisphereLight args={['#ffffff', '#202020', 1.1]} />
      <directionalLight position={[10, 20, 8]} intensity={1.2} />
      <mesh
        position={centre}
        rotation={FLOOR_ROTATION}
        onPointerMove={onMove}
        onPointerLeave={() => onHover(null)}
      >
        <planeGeometry args={[w, d]} />
        <meshBasicMaterial
          map={textures[heightIndex] ?? null}
          transparent
          toneMapped={false}
          depthWrite={false}
        />
      </mesh>
      <mesh geometry={walls}>
        <meshLambertMaterial vertexColors />
      </mesh>
      <mesh geometry={pins}>
        <meshLambertMaterial color={PIN_COLOR} />
      </mesh>
    </group>
  );
}
