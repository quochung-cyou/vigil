/**
 * Expanding rings on the floor around a resident while an alarm episode is
 * open (the room node's record, data/home/episodes), in the colour of its
 * headline's severity (the panel names it; the ring only
 * draws the eye). One pulse per resident stays mounted for the session and
 * is shown, coloured and animated every frame, so an alarm starting never
 * mounts (and compiles) anything mid-playback.
 */
import { useFrame } from '@react-three/fiber';
import { useMemo, useRef } from 'react';
import { AdditiveBlending, Color, type Group, type Mesh, type MeshBasicMaterial } from 'three';
import { openHeadlineOf } from '@/data/home/episodes';
import { useEpisodes } from '@/data/store/hooks';
import { currentTime } from '@/data/store/playbackStore';
import { FLOOR_ROTATION, toScene } from '@/scene/coords';
import { useSceneFrame } from '@/scene/frame/sceneFrameContext';
import { GLOW, PALETTE } from '@/scene/materials/palette';

const RINGS = 3;
const PERIOD_S = 2.2;

function Pulse({ residentId }: { residentId: string }) {
  const frame = useSceneFrame();
  const episodes = useEpisodes();
  const group = useRef<Group>(null);
  const rings = useRef<(Mesh | null)[]>([]);
  const critical = useMemo(() => new Color(PALETTE.alarm.critical).multiplyScalar(GLOW.medium), []);
  const warning = useMemo(() => new Color(PALETTE.alarm.warning).multiplyScalar(GLOW.medium), []);
  useFrame(({ clock }) => {
    const g = group.current;
    if (!g) return;
    const t = currentTime();
    const head = openHeadlineOf(episodes, residentId, t);
    const person = head ? frame.current?.people.find((p) => p.id === residentId) : undefined;
    g.visible = Boolean(person);
    if (!head || !person) return;
    g.position.set(...toScene(person.position, 0.015));
    const color = head.severity === 'Alarm' ? critical : warning;
    rings.current.forEach((ring, i) => {
      if (!ring) return;
      const k = (((clock.elapsedTime / PERIOD_S + i / RINGS) % 1) + 1) % 1;
      ring.scale.setScalar(0.35 + k * 1.1);
      const m = ring.material as MeshBasicMaterial;
      m.opacity = (1 - k) * 0.8;
      m.color.copy(color);
    });
  });
  return (
    <group ref={group} rotation={FLOOR_ROTATION} visible={false}>
      {Array.from({ length: RINGS }, (_, i) => (
        <mesh key={i} ref={(el) => void (rings.current[i] = el)} renderOrder={2}>
          <ringGeometry args={[0.9, 1, 64]} />
          <meshBasicMaterial
            color={warning}
            transparent
            depthWrite={false}
            blending={AdditiveBlending}
            toneMapped={false}
          />
        </mesh>
      ))}
    </group>
  );
}

/** A pulse for every resident in the world. */
export function AlarmPulses({ residentIds }: { residentIds: readonly string[] }) {
  return (
    <group>
      {residentIds.map((id) => (
        <Pulse key={id} residentId={id} />
      ))}
    </group>
  );
}
