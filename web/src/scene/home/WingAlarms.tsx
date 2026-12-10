/**
 * Where the wing needs attention: while an apartment has an open alarm
 * episode (as its room node recorded it: opened and not yet resolved, by a
 * carer or the node itself; data/home/episodes), its floor is tinted and
 * outlined in the colour of the episode's headline and rings expand
 * around the resident. Critical (alarm) and warning (alert) differ in more
 * than hue: critical is red with a fast pulse, warning amber with a slow
 * one, and the chips and tiles name the status with an icon and words.
 *
 * One set per apartment stays mounted for the session: both outlines
 * pre-styled (switching only visibility, so no shader ever recompiles), the
 * tint and rings coloured and animated every frame.
 */
import { useFrame } from '@react-three/fiber';
import { memo, useMemo, useRef } from 'react';
import {
  AdditiveBlending,
  Color,
  ShapeGeometry,
  type Group,
  type Mesh,
  type MeshBasicMaterial,
} from 'three';
import type { AlarmEpisode, WingApartment, WingRecording } from '@/data/contract';
import { currentTime } from '@/data/store/playbackStore';
import { homeEpisodes, openHeadlineOf } from '@/data/home/episodes';
import { apartmentPolygons, boundsOf } from '@/data/home/wingDerive';
import type { Vec2 } from '@/lib/vec';
import { polygonShape } from '@/scene/apartment/shapes';
import { FLOOR_ROTATION, toScene } from '@/scene/coords';
import { GLOW, PALETTE } from '@/scene/materials/palette';
import { FatLine } from '@/scene/parts/lines';
import { useWingFrame } from './wingFrameContext';

const RINGS = 3;
const TINT_LIFT_M = 0.012;
const RING_LIFT_M = 0.02;
const OUTLINE_LIFT_M = 0.03;

type Level = 'critical' | 'warning';

/** How each status reads [D]: base colour for the floor tint, HDR for the glowing outline and rings. */
const STYLE: Record<
  Level,
  { tint: Color; glow: Color; periodS: number; opacity: [number, number] }
> = {
  critical: {
    tint: new Color(PALETTE.alarm.critical),
    glow: new Color(PALETTE.alarm.critical).multiplyScalar(GLOW.medium),
    periodS: 1.1,
    opacity: [0.24, 0.42],
  },
  warning: {
    tint: new Color(PALETTE.alarm.warning),
    glow: new Color(PALETTE.alarm.warning).multiplyScalar(GLOW.medium),
    periodS: 3.2,
    opacity: [0.16, 0.28],
  },
};

function outline(polygons: readonly Vec2[][]): Vec2[] {
  const b = boundsOf(polygons);
  return [
    [b.min[0], b.min[1]],
    [b.max[0], b.min[1]],
    [b.max[0], b.max[1]],
    [b.min[0], b.max[1]],
    [b.min[0], b.min[1]],
  ];
}

function ApartmentAlarm({
  apt,
  polygons,
  episodes,
}: {
  apt: WingApartment;
  polygons: readonly Vec2[][];
  episodes: readonly AlarmEpisode[];
}) {
  const frame = useWingFrame();
  const tint = useRef<Group>(null);
  const rings = useRef<Group>(null);
  const lines = useRef<Record<Level, Group | null>>({ critical: null, warning: null });
  const ringMeshes = useRef<(Mesh | null)[]>([]);
  const tintMeshes = useRef<(Mesh | null)[]>([]);
  const shapes = useMemo(() => polygons.map((p) => new ShapeGeometry(polygonShape(p))), [polygons]);
  const border = useMemo(
    () => outline(polygons).map((p) => toScene(p, OUTLINE_LIFT_M)),
    [polygons],
  );

  useFrame(({ clock }) => {
    const t = currentTime();
    const head = openHeadlineOf(episodes, apt.residentId, t);
    const tg = tint.current;
    const rg = rings.current;
    if (!tg || !rg) return;
    const level: Level | null = head ? (head.severity === 'Alarm' ? 'critical' : 'warning') : null;
    tg.visible = level !== null;
    rg.visible = false;
    for (const l of ['critical', 'warning'] as const) {
      const g = lines.current[l];
      if (g) g.visible = l === level;
    }
    if (!level) return;
    const s = STYLE[level];
    const phase = clock.elapsedTime / s.periodS;
    const pulse = 0.5 + 0.5 * Math.sin(phase * Math.PI * 2);
    for (const m of tintMeshes.current) {
      if (!m) continue;
      const mat = m.material as MeshBasicMaterial;
      mat.color.copy(s.tint);
      mat.opacity = s.opacity[0] + (s.opacity[1] - s.opacity[0]) * pulse;
    }
    const person = frame.current?.people.find((p) => p.id === apt.residentId);
    if (!person) return;
    rg.visible = true;
    rg.position.set(...toScene(person.position, RING_LIFT_M));
    ringMeshes.current.forEach((ring, i) => {
      if (!ring) return;
      const k = (((phase + i / RINGS) % 1) + 1) % 1;
      ring.scale.setScalar(0.35 + k * 1.1);
      const mat = ring.material as MeshBasicMaterial;
      mat.opacity = (1 - k) * 0.8;
      mat.color.copy(s.glow);
    });
  });

  return (
    <group>
      <group ref={tint} visible={false} position={[0, TINT_LIFT_M, 0]} rotation={FLOOR_ROTATION}>
        {shapes.map((g, i) => (
          <mesh
            key={i}
            ref={(el) => void (tintMeshes.current[i] = el)}
            geometry={g}
            renderOrder={1}
          >
            <meshBasicMaterial
              color={STYLE.warning.tint}
              transparent
              opacity={0.2}
              depthWrite={false}
              toneMapped={false}
            />
          </mesh>
        ))}
      </group>
      {(['critical', 'warning'] as const).map((l) => (
        <group
          key={l}
          visible={false}
          ref={(el) => {
            lines.current[l] = el;
          }}
        >
          <FatLine
            points={border}
            color={STYLE[l].glow}
            lineWidth={l === 'critical' ? 3 : 2.2}
            toneMapped={false}
            transparent
            opacity={0.95}
            depthTest={false}
            renderOrder={6}
          />
        </group>
      ))}
      <group ref={rings} visible={false}>
        <group rotation={FLOOR_ROTATION}>
          {Array.from({ length: RINGS }, (_, i) => (
            <mesh key={i} ref={(el) => void (ringMeshes.current[i] = el)} renderOrder={2}>
              <ringGeometry args={[0.9, 1, 64]} />
              <meshBasicMaterial
                color={STYLE.warning.glow}
                transparent
                depthWrite={false}
                blending={AdditiveBlending}
                toneMapped={false}
              />
            </mesh>
          ))}
        </group>
      </group>
    </group>
  );
}

export const WingAlarms = memo(function WingAlarms({ wing }: { wing: WingRecording }) {
  const episodes = useMemo(() => homeEpisodes(wing), [wing]);
  const polygons = useMemo(() => apartmentPolygons(wing), [wing]);
  return (
    <group>
      {wing.apartments.map((apt) => (
        <ApartmentAlarm
          key={apt.id}
          apt={apt}
          polygons={polygons.get(apt.id) ?? []}
          episodes={episodes}
        />
      ))}
    </group>
  );
});
