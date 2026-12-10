import { useRef } from 'react';
import type { Object3D } from 'three';
import type { SceneVec3 } from '@/scene/coords';
import { StageLabel } from '@/scene/labels/LabelLayer';

export interface PartLabelProps {
  /** Anchor in the parent group's scene coordinates. */
  at: SceneVec3;
  title: string;
  detail?: string;
  visible: boolean;
  /** Higher wins a slot when labels compete. */
  priority?: number;
}

/**
 * A label for a part of the robot model, drawn by the stage kit's label
 * layer (glass pill, leader line, the detail on hover, no pile-ups). The
 * anchor rides the part's group, so the label follows the explode and the
 * neck. Needs a LabelLayer around the scene, as the Hardware page has.
 */
export function PartLabel({ at, title, detail, visible, priority = 1 }: PartLabelProps) {
  const anchor = useRef<Object3D>(null);
  return (
    <object3D ref={anchor} position={at}>
      {visible ? (
        <StageLabel follow={anchor} title={title} caption={detail} priority={priority} />
      ) : null}
    </object3D>
  );
}
