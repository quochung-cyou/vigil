import type { Role } from '@/data/contract';
import { useSceneFrame } from '@/scene/frame/sceneFrameContext';
import { PosedPerson } from './PosedPerson';

// No page-wide preload: each person fetches only the character they are drawn
// as (eight characters' close-up files would be about 19 MB; a twin shows two).

/** A tracked person from the feed, posed from the interpolated frame every frame (full detail). */
export function Person({ id, role }: { id: string; role: Role }) {
  const frame = useSceneFrame();
  return (
    <PosedPerson
      id={id}
      role={role}
      lod="lod0"
      source={() => frame.current?.people.find((p) => p.id === id) ?? null}
    />
  );
}
