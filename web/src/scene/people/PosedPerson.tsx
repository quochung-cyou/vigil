/**
 * A person drawn from any PersonFrame source (read every frame): the feed's
 * interpolated frames in the twin, the wing's frames, or a placement from
 * the day timeline. Every page draws the same realistic rigged humans
 * (scene/people/human); staff also get a green floor ring.
 */
import type { PersonFrame, Role } from '@/data/contract';
import { HumanFigure } from './human/HumanFigure';
import { BodyStyled } from './points/BodyStyled';
import type { Lod } from './human/humanManifest';
import { StaffMarker } from './StaffMarker';
import { useFrame } from '@react-three/fiber';
import { useRef } from 'react';
import type { Group } from 'three';
import { toScene } from '@/scene/coords';

export interface PosedPersonProps {
  id: string;
  role: Role;
  source: () => PersonFrame | null;
  /** Level of detail: LOD0 for close views (the twin), LOD1 (default) for floors and wards. */
  lod?: Lod;
}

/** The staff floor ring follows the person on the floor plan. */
function StaffRing({ source }: { source: () => PersonFrame | null }) {
  const group = useRef<Group>(null);
  useFrame(() => {
    const g = group.current;
    const person = source();
    if (!g) return;
    g.visible = person !== null;
    if (person) g.position.set(...toScene(person.position));
  });
  return (
    <group ref={group} visible={false}>
      <StaffMarker />
    </group>
  );
}

export function PosedPerson({ id, role, source, lod = 'lod1' }: PosedPersonProps) {
  return (
    <>
      <BodyStyled role={role}>
        <HumanFigure id={id} role={role} source={source} lod={lod} />
      </BodyStyled>
      {role === 'Staff' ? <StaffRing source={source} /> : null}
    </>
  );
}
