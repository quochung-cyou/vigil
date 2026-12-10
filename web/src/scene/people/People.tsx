import { Person } from './Person';
import { usePeopleCast } from './usePeopleCast';

/**
 * Everyone in the recording, each mounted for the whole session and posed
 * every frame; a figure hides itself while its person is absent, so someone
 * walking in never mounts (and compiles) anything mid-playback.
 */
export function People() {
  const cast = usePeopleCast();
  return (
    <group>
      {cast.map((p) => (
        <Person key={p.id} id={p.id} role={p.role} />
      ))}
    </group>
  );
}
