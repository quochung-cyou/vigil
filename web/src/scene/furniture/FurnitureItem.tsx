/**
 * One piece of furniture: placed at its footprint and yaw, turned so its
 * inferred front matches the canonical model, optionally outlined as a
 * detection. Movable items follow `WorldFrame.objects` every frame. Tall
 * pieces standing against a wall that is cut away for the camera are cut
 * too, like a section model, so they never hide the room: the model is
 * drawn at the cut height under a section cap.
 *
 * Cutting allocates nothing on the GPU: the models build their parts from
 * shared unit geometries scaled by the height (no geometry depends on it),
 * and the cap stays mounted for the session, only shown while cut, so its
 * material is compiled with everything else at load.
 */
import { useFrame } from '@react-three/fiber';
import { useMemo, useRef, useState } from 'react';
import type { Group } from 'three';
import type { Furniture, Layout } from '@/data/contract';
import { toScene, yawToScene } from '@/scene/coords';
import { useSceneFrame } from '@/scene/frame/sceneFrameContext';
import { useMaterials } from '@/scene/materials/materialsContext';
import { Block } from '@/scene/parts/primitives';
import { DetectionCuboid } from './DetectionCuboid';
import { DETECTED_KINDS, FURNITURE_MODELS } from './models';
import { inferOrientation, nearestBackWall } from './orientation';

/** Pieces taller than this are cut when their wall is cut below them. */
const TALL_M = 1.3;
/** Height a cut piece is drawn at. */
const CUT_M = 0.95;
/** Marks a subtree that the static batch must leave alone (scene/parts/batch). */
const NO_BATCH = { noBatch: true };

export interface FurnitureItemProps {
  item: Furniture;
  layout: Layout;
  showDetection: boolean;
  /** Current wall cut heights by wall id (from the walls). */
  cuts: Map<string, number>;
}

export function FurnitureItem({ item, layout, showDetection, cuts }: FurnitureItemProps) {
  const m = useMaterials();
  const group = useRef<Group>(null);
  const frame = useSceneFrame();
  const o = useMemo(() => inferOrientation(item, layout), [item, layout]);
  const wallId = useMemo(
    () => (o.height > TALL_M ? (nearestBackWall(item, o.front, layout)?.wallId ?? null) : null),
    [item, layout, o],
  );
  const [cut, setCut] = useState(false);
  const Model = FURNITURE_MODELS[item.kind];

  useFrame(() => {
    if (wallId) {
      const shouldCut = (cuts.get(wallId) ?? Infinity) < o.height - 0.05;
      if (shouldCut !== cut) setCut(shouldCut);
    }
    if (!item.movable || !group.current) return;
    const pose = frame.current?.objects.find((obj) => obj.id === item.id);
    if (!pose) return;
    group.current.position.set(...toScene(pose.position));
    group.current.rotation.y = yawToScene(pose.yawRad);
  });

  const h = cut ? CUT_M : o.height;
  // Items that move or are re-shaped by the cutaway stay out of the apartment's static batch.
  const dynamic = item.movable || wallId !== null;
  const userData = useMemo(
    () => ({ statsCategory: `furniture:${item.kind}`, ...(dynamic ? NO_BATCH : {}) }),
    [item.kind, dynamic],
  );
  return (
    <group
      ref={group}
      position={toScene(item.position)}
      rotation={[0, yawToScene(item.yawRad), 0]}
      userData={userData}
    >
      <group rotation={[0, o.canonicalYaw, 0]}>
        <Model w={o.width} d={o.depth} h={h} />
        {wallId ? (
          <group visible={cut}>
            <Block
              at={[0, 0, CUT_M + 0.005]}
              size={[o.width, o.depth, 0.01]}
              material={m.wallCap}
            />
          </group>
        ) : null}
        {DETECTED_KINDS.has(item.kind) ? (
          // Mounted for the session; the detections layer only shows or hides it.
          <group visible={showDetection} userData={NO_BATCH}>
            <DetectionCuboid w={o.width} d={o.depth} h={o.height} />
          </group>
        ) : null}
      </group>
    </group>
  );
}
