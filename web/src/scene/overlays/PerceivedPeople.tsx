/**
 * Where the camera model put each person: a translucent floor marker at the
 * perceived floor position (back-projected through the fisheye calibration),
 * in the person's perceived role colour, and a thin line to the true person
 * when the two differ. The perception frame shown is the latest one captured
 * at or before the playback time (5 Hz: the marker steps as the model does).
 *
 * The marker pool is sized from the recording (most people in any frame),
 * mounted once and only moved, shown and hidden in useFrame; materials and
 * geometries are shared and nothing is allocated per frame.
 */
import { useFrame } from '@react-three/fiber';
import { useEffect, useMemo, useRef } from 'react';
import {
  CircleGeometry,
  DoubleSide,
  MeshBasicMaterial,
  RingGeometry,
  type Group,
  type Mesh,
} from 'three';
import type { PerceptionRecording, Role } from '@/data/contract';
import { maxPeoplePerFrame } from '@/data/perception/derive';
import { frameIndexAtOrBefore } from '@/data/perception/frameLookup';
import { useWorldPerception } from '@/data/perception/stores';
import { currentTime } from '@/data/store/playbackStore';
import { FLOOR_ROTATION, writeSceneVec } from '@/scene/coords';
import { useSceneFrame } from '@/scene/frame/sceneFrameContext';
import { PALETTE } from '@/scene/materials/palette';
import { DynamicFatLine, type DynamicLineHandle } from '@/scene/parts/lines';
import { matchTruth, SAME_PLACE_M } from './perceivedMatch';

/** Marker heights above the floor, metres (above the floor's own decals). */
const MARKER_Z = 0.014;
const LINE_Z = 0.02;

interface Materials {
  ring: Record<'Resident' | 'Staff', MeshBasicMaterial>;
  disc: Record<'Resident' | 'Staff', MeshBasicMaterial>;
}

function useMaterials(): Materials {
  const m = useMemo<Materials>(() => {
    const ring = (color: string) =>
      new MeshBasicMaterial({
        color,
        transparent: true,
        opacity: 0.9,
        depthWrite: false,
        toneMapped: false,
        side: DoubleSide,
      });
    const disc = (color: string) =>
      new MeshBasicMaterial({
        color,
        transparent: true,
        opacity: 0.2,
        depthWrite: false,
        toneMapped: false,
        side: DoubleSide,
      });
    return {
      ring: { Resident: ring(PALETTE.resident), Staff: ring(PALETTE.staff) },
      disc: { Resident: disc(PALETTE.resident), Staff: disc(PALETTE.staff) },
    };
  }, []);
  useEffect(
    () => () => {
      for (const k of ['Resident', 'Staff'] as const) {
        m.ring[k].dispose();
        m.disc[k].dispose();
      }
    },
    [m],
  );
  return m;
}

function roleKey(role: Role): 'Resident' | 'Staff' {
  return role === 'Resident' ? 'Resident' : 'Staff';
}

function Pool({ recording }: { recording: PerceptionRecording }) {
  const size = useMemo(() => maxPeoplePerFrame(recording.frames), [recording]);
  const materials = useMaterials();
  const geometry = useMemo(
    () => ({ ring: new RingGeometry(0.17, 0.22, 48), disc: new CircleGeometry(0.17, 48) }),
    [],
  );
  useEffect(
    () => () => {
      geometry.ring.dispose();
      geometry.disc.dispose();
    },
    [geometry],
  );
  const frame = useSceneFrame();
  const groups = useRef<(Group | null)[]>([]);
  const rings = useRef<(Mesh | null)[]>([]);
  const discs = useRef<(Mesh | null)[]>([]);
  const lines = useRef<(DynamicLineHandle | null)[]>([]);
  const scratch = useMemo(() => new Float32Array(3), []);
  const segment = useMemo(() => new Float32Array(6), []);

  useFrame(() => {
    const i = frameIndexAtOrBefore(recording.frames, currentTime());
    const seen = recording.frames[i]?.people;
    const truth = frame.current?.people;
    for (let k = 0; k < size; k += 1) {
      const g = groups.current[k];
      const line = lines.current[k];
      if (!g) continue;
      const p = seen?.[k];
      const at = p?.position;
      if (!p || !at) {
        g.visible = false;
        line?.clear();
        continue;
      }
      g.visible = true;
      writeSceneVec(scratch, 0, at[0], at[1], MARKER_Z);
      g.position.fromArray(scratch);
      const key = roleKey(p.role);
      const ring = rings.current[k];
      const disc = discs.current[k];
      if (ring) ring.material = materials.ring[key];
      if (disc) disc.material = materials.disc[key];
      const t = truth ? matchTruth(truth, p.role, at[0], at[1]) : null;
      if (!line) continue;
      if (!t || Math.hypot(t.position[0] - at[0], t.position[1] - at[1]) < SAME_PLACE_M) {
        line.clear();
        continue;
      }
      writeSceneVec(segment, 0, at[0], at[1], LINE_Z);
      writeSceneVec(segment, 3, t.position[0], t.position[1], LINE_Z);
      line.set(segment, 2);
    }
  });

  return (
    <group>
      {Array.from({ length: size }, (_, k) => (
        <group key={k}>
          <group
            ref={(el) => void (groups.current[k] = el)}
            rotation={FLOOR_ROTATION}
            visible={false}
          >
            <mesh
              ref={(el) => void (discs.current[k] = el)}
              geometry={geometry.disc}
              material={materials.disc.Resident}
              renderOrder={2}
            />
            <mesh
              ref={(el) => void (rings.current[k] = el)}
              geometry={geometry.ring}
              material={materials.ring.Resident}
              renderOrder={3}
            />
          </group>
          <DynamicFatLine
            ref={(el) => void (lines.current[k] = el)}
            capacity={2}
            color={PALETTE.offWhite}
            lineWidth={1.5}
            opacity={0.75}
            transparent
            depthWrite={false}
            toneMapped={false}
            renderOrder={3}
          />
        </group>
      ))}
    </group>
  );
}

/** The camera model's people in 3D, for the recording being played (nothing without its perception). */
export function PerceivedPeople() {
  const { recording } = useWorldPerception();
  return recording ? <Pool recording={recording} /> : null;
}
