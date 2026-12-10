/**
 * All walls of the cutaway model as two instanced meshes: wall bodies and
 * the thin section caps on cut pieces (two draw calls for the whole layout
 * instead of two per wall piece).
 *
 * Every frame each wall works out how far it should be cut for the current
 * camera and eases toward that height (shared with openings and furniture
 * through `cuts`). Only walls whose height actually moved re-write their
 * instance matrices, and the GPU upload happens only when something moved,
 * so a settled view costs nothing. Hidden pieces get a zero matrix (no
 * fragments, no shadow). The shadow scheduler sees the instance-matrix
 * version change and redraws shadows exactly when the walls move.
 */
import { useFrame, useThree } from '@react-three/fiber';
import { useMemo, useRef } from 'react';
import { Matrix4, Object3D, Vector3, type InstancedMesh } from 'three';
import type { Layout, Wall } from '@/data/contract';
import { normalize2 } from '@/lib/geometry2d';
import { damp } from '@/lib/math';
import { toSceneSize, toSceneVec, yawToScene } from '@/scene/coords';
import { UNIT_BOX } from '@/scene/materials/geometries';
import { useMaterials } from '@/scene/materials/materialsContext';
import {
  classifyWall,
  clipPiece,
  cutHeight,
  pieceBox,
  wallPieces,
  type WallClass,
  type WallPiece,
} from './wallGeometry';

const CAP_T = 0.01;
/** A wall whose eased cut height moved less than this since it was last drawn is not re-written, metres. */
const SETTLED_M = 1e-4;
const HIDDEN = new Matrix4().makeScale(0, 0, 0);
const FALLBACK_PIECE: WallPiece = { u0: 0, u1: 1, z0: 0, z1: 1, kind: 'solid' };

interface WallEntry {
  wall: Wall;
  cls: WallClass;
  pieces: readonly WallPiece[];
  /** Scene yaw of the wall's pieces. */
  yaw: number;
  /** Index of the wall's first piece in the instance arrays. */
  first: number;
}

function wallEntries(layout: Layout): WallEntry[] {
  let first = 0;
  return layout.walls.map((wall) => {
    const pieces = wallPieces(wall, layout.openings);
    const yaw = yawToScene(pieceBox(wall, pieces[0] ?? FALLBACK_PIECE).yaw);
    const entry = { wall, cls: classifyWall(wall, layout.rooms), pieces, yaw, first };
    first += pieces.length;
    return entry;
  });
}

/** Write one instance: the piece's box (or hidden), with an optional scene-z override (cap depth). */
function writeInstance(
  mesh: InstancedMesh,
  index: number,
  wall: Wall,
  piece: WallPiece | null,
  yaw: number,
  scratch: Object3D,
  depthZ?: number,
): void {
  if (!piece) {
    mesh.setMatrixAt(index, HIDDEN);
    return;
  }
  const box = pieceBox(wall, piece);
  scratch.position.set(...toSceneVec(box.center));
  scratch.rotation.set(0, yaw, 0);
  scratch.scale.set(...toSceneSize(box.size));
  if (depthZ !== undefined) scratch.scale.z = depthZ;
  scratch.updateMatrix();
  mesh.setMatrixAt(index, scratch.matrix);
}

/** All walls of the layout, each cut away for the camera on its own. */
export function Walls({ layout, cuts }: { layout: Layout; cuts: Map<string, number> }) {
  const m = useMaterials();
  const camera = useThree((s) => s.camera);
  const walls = useMemo(() => wallEntries(layout), [layout]);
  const count = walls.reduce((n, w) => n + w.pieces.length, 0);
  // Current eased heights, and the heights last written to the instances (NaN: never).
  const heights = useMemo(
    () => ({
      current: Float32Array.from(walls, (w) => w.wall.heightM),
      drawn: new Float32Array(walls.length).fill(Number.NaN),
    }),
    [walls],
  );
  const bodies = useRef<InstancedMesh>(null);
  const caps = useRef<InstancedMesh>(null);
  const scratch = useMemo(() => ({ obj: new Object3D(), forward: new Vector3() }), []);

  useFrame((_, dt) => {
    const b = bodies.current;
    const c = caps.current;
    if (!b || !c) return;
    camera.getWorldDirection(scratch.forward);
    const toCamera = normalize2([-scratch.forward.x, scratch.forward.z]);
    let moved = false;
    walls.forEach((w, wi) => {
      const prev = heights.current[wi] ?? w.wall.heightM;
      const h = damp(prev, cutHeight(w.wall, w.cls, toCamera), 5, dt);
      heights.current[wi] = h;
      cuts.set(w.wall.id, h);
      const drawn = heights.drawn[wi] ?? Number.NaN;
      if (Math.abs(h - drawn) < SETTLED_M) return;
      heights.drawn[wi] = h;
      moved = true;
      w.pieces.forEach((piece, i) => {
        const k = w.first + i;
        const clipped = clipPiece(piece, h);
        writeInstance(b, k, w.wall, clipped, w.yaw, scratch.obj);
        const capped = clipped !== null && clipped.z1 < piece.z1 - 0.004;
        const cap = capped ? { ...clipped, z0: clipped.z1, z1: clipped.z1 + CAP_T } : null;
        writeInstance(c, k, w.wall, cap, w.yaw, scratch.obj, w.wall.thicknessM + 0.004);
      });
    });
    if (moved) {
      b.instanceMatrix.needsUpdate = true;
      c.instanceMatrix.needsUpdate = true;
    }
  });

  if (count === 0) return null;
  return (
    <group>
      {/* Bounds change as walls are cut; culling would use stale ones (walls are always in view). */}
      <instancedMesh
        key={`bodies-${count}`}
        ref={bodies}
        args={[UNIT_BOX, m.wall, count]}
        castShadow
        receiveShadow
        frustumCulled={false}
      />
      <instancedMesh
        key={`caps-${count}`}
        ref={caps}
        args={[UNIT_BOX, m.wallCap, count]}
        frustumCulled={false}
      />
    </group>
  );
}
