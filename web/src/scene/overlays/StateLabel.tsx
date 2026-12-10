/**
 * A small glass label above a resident: the state the system detected and
 * how long it has lasted (icon + text, never colour alone). Staff get a
 * plain "Staff" tag. Follows the person every frame without re-rendering.
 */
import { Html } from '@react-three/drei';
import { useFrame } from '@react-three/fiber';
import { useRef } from 'react';
import type { Group } from 'three';
import type { Role } from '@/data/contract';
import { segmentAt } from '@/data/derive/stateSegments';
import { useDetectedSegments } from '@/data/store/derivedHooks';
import { usePlaybackTime } from '@/data/store/hooks';
import { formatTimer } from '@/lib/format';
import { STATE_TEXT } from '@/dashboard/state/stateText';
import { StatusIcon } from '@/ui/icons/StatusIcon';
import { toScene } from '@/scene/coords';
import { useSceneFrame } from '@/scene/frame/sceneFrameContext';
import { labelHeight } from './labelHeight';
import styles from './StateLabel.module.css';

function ResidentText({ id }: { id: string }) {
  const detected = useDetectedSegments(id);
  const t = usePlaybackTime(1);
  // Only what the system detected; no label before the first detection (never the truth).
  const segment = segmentAt(detected, t);
  if (!segment) return null;
  const text = STATE_TEXT[segment.state];
  return (
    <span className={styles.label} data-tone={text.tone}>
      <StatusIcon tone={text.tone} size={13} />
      <span>{text.label}</span>
      <span className={styles.timer}>{formatTimer(t - segment.start)}</span>
    </span>
  );
}

export function StateLabel({ id, role }: { id: string; role: Role }) {
  const frame = useSceneFrame();
  const group = useRef<Group>(null);
  useFrame(() => {
    const person = frame.current?.people.find((p) => p.id === id);
    if (!group.current || !person) return;
    group.current.position.set(...toScene(person.position, labelHeight(person)));
  });
  return (
    <group ref={group}>
      <Html center zIndexRange={[15, 0]} pointerEvents="none" className={styles.anchor}>
        {role === 'Resident' ? (
          <ResidentText id={id} />
        ) : (
          <span className={styles.label} data-role="staff">
            <span className={styles.dot} aria-hidden />
            <span>{role}</span>
          </span>
        )}
      </Html>
    </group>
  );
}
