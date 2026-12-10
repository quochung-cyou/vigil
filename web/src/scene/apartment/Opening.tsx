import { useFrame } from '@react-three/fiber';
import { useMemo, useRef } from 'react';
import type { Group, Mesh } from 'three';
import type { Layout, Opening as OpeningSpec, Wall } from '@/data/contract';
import { toSceneSize, toSceneVec, yawToScene } from '@/scene/coords';
import { useDoors } from '@/scene/frame/doorsContext';
import { UNIT_BOX } from '@/scene/materials/geometries';
import { useMaterials } from '@/scene/materials/materialsContext';
import { StaticBatch } from '@/scene/parts/batch';
import { leafFromDoors } from './doorLeaf';
import { openingTop, openingTrim } from './openingGeometry';
import { wallFrame } from './wallGeometry';

/** Marks a subtree that the static batch must leave alone (scene/parts/batch). */
const NO_BATCH = { noBatch: true };

export interface OpeningProps {
  opening: OpeningSpec;
  wall: Wall;
  /** The layout the opening is in: a door leaf turns into one of its rooms. */
  layout: Layout;
  cuts: Map<string, number>;
}

/**
 * Window (frame, mullion, glass) or door casing; hidden while its wall is cut
 * below it. The frame pieces share one material and are drawn as one merged
 * mesh inside the toggled group, so hiding the opening still hides it all.
 * A door with a leaf draws it where the frame's `doors` puts it
 * (`leafBox`, the contract's geometry; the angles from `useDoors`: the
 * episode frame, or the wing frame in the overview), and none in a frame
 * without it.
 */
export function Opening({ opening, wall, layout, cuts }: OpeningProps) {
  const m = useMaterials();
  const group = useRef<Group>(null);
  const leaf = useRef<Mesh>(null);
  const doors = useDoors();
  const trim = useMemo(() => openingTrim(wall, opening), [wall, opening]);
  const yaw = yawToScene(wallFrame(wall).angle);
  const top = openingTop(wall, opening);

  useFrame(() => {
    if (group.current) group.current.visible = (cuts.get(wall.id) ?? wall.heightM) >= top - 0.02;
    const mesh = leaf.current;
    if (!mesh) return;
    const box = leafFromDoors(layout, opening.id, doors());
    mesh.visible = box !== null;
    if (!box) return;
    mesh.position.set(...toSceneVec([box.centre[0], box.centre[1], (box.zM[0] + box.zM[1]) / 2]));
    mesh.scale.set(...toSceneSize(box.sizeM));
    mesh.rotation.set(0, yawToScene(box.yawRad), 0);
  });

  return (
    <group ref={group}>
      <StaticBatch version={trim}>
        {trim.frame.map((box, i) => (
          <mesh
            key={i}
            geometry={UNIT_BOX}
            material={m.offWhite}
            position={toSceneVec(box.center)}
            scale={toSceneSize(box.size)}
            rotation={[0, yaw, 0]}
            castShadow
          />
        ))}
      </StaticBatch>
      {trim.glass ? (
        <mesh
          geometry={UNIT_BOX}
          material={m.glass}
          position={toSceneVec(trim.glass.center)}
          scale={toSceneSize(trim.glass.size)}
          rotation={[0, yaw, 0]}
          renderOrder={1}
        />
      ) : null}
      {opening.leaf ? (
        <mesh ref={leaf} geometry={UNIT_BOX} material={m.doorWood} visible={false} castShadow userData={NO_BATCH} />
      ) : null}
    </group>
  );
}
