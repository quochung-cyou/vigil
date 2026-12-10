/**
 * A realistic rigged person driven every frame by a PersonFrame source,
 * placed on its support (floor, seat, mattress).
 *
 * When the frame carries its recorded body (`PersonFrame.body`, from
 * code/crates/vigil-body: the same pose the ceiling camera renderer draws),
 * the figure shows exactly that pose (`createBodyPoser`): clips, weights,
 * heading, inverse kinematics and breathing all come from the recording.
 * Frames without a recorded body (sources that do not record poses yet)
 * play the state's clip with a cross-fade, walk cycles timed to the
 * measured ground speed, by the same rules (`humanRig`, mirrored from
 * vigil-body's `rig`). Breathing moves the files' breath morph targets at
 * physical size (no magnification), recorded or from the frame's excursions.
 *
 * Level of detail: under a scene detail provider (scene/parts/batch, the
 * care-home wing) a figure carries all three levels on one bone hierarchy
 * and one mixer and shows the one matching the room's level (full → LOD0,
 * reduced → LOD1, far → LOD2, same rule and hysteresis as the batches);
 * elsewhere it carries the one level it is given. Switching only toggles
 * visibility, so it allocates nothing and cannot pop.
 *
 * Mounted for the session: an absent person is hidden, not unmounted. For
 * its first frames a figure is drawn below the floor with every level shown,
 * so all geometry and bone textures are uploaded at load and nothing is
 * allocated when the person first walks in. Nothing here allocates per frame.
 */
import { useFrame, useThree } from '@react-three/fiber';
import { useContext, useEffect, useMemo, useRef } from 'react';
import type { PersonFrame, Role } from '@/data/contract';
import { writeSceneVec } from '@/scene/coords';
import {
  BatchLodContext,
  chooseLevel,
  pxPerMetre,
  type DetailLevel,
  type LodConfig,
} from '@/scene/parts/batch';
import { Group, type AnimationClip, type Mesh } from 'three';
import { BedsContext, bedIndexOf } from './beds';
import { createBodyPoser } from './bodyPose';
import { coverOf, drapeDuvet, type DuvetDrape } from './duvet';
import { breatheDuvet, duvetMesh, rigBody } from './duvetMesh';
import { buildHumanRig, showAllLods, showLod, useHumanGltf, type HumanRig } from './humanAssets';
import { HUMANS, supportLift, type Lod } from './humanManifest';
import {
  characterFor,
  clipFor,
  clipForPerson,
  CROSSFADE_S,
  dampAngle,
  figureYaw,
  lodForLevel,
  smoothSpeed,
  walkTimeScale,
  WALK_CLIPS,
  type ClipName,
} from './humanRig';

/** Frames drawn below the floor at load so the GPU resources exist before first use. */
const WARM_FRAMES = 2;
const WARM_DEPTH_M = -50;
/** Heading follow rate (1/s) and speed smoothing time constant (s) [D]. */
const TURN_RATE = 8;
const SPEED_TAU_S = 0.25;
/** A per-frame displacement faster than this is a seek, not walking (m/s) [D]. */
const JUMP_MPS = 6;

export interface HumanFigureProps {
  id: string;
  role: Role;
  source: () => PersonFrame | null;
  /** The level carried when no scene detail provider is present. */
  lod: Lod;
}

export function HumanFigure(props: HumanFigureProps) {
  const lodConfig = useContext(BatchLodContext);
  return lodConfig ? <LeveledFigure {...props} config={lodConfig} /> : <FixedFigure {...props} />;
}

/** One level of detail, always shown (the twin, the ward, the day ring). */
function FixedFigure({ id, role, source, lod }: HumanFigureProps) {
  const character = characterFor(id, role);
  const g = useHumanGltf(character, lod);
  const rig = useMemo(
    () => buildHumanRig([{ lod, scene: g.scene, clips: g.animations }]),
    [g, lod],
  );
  return (
    <FigureDriver
      rig={rig}
      clips={g.animations}
      role={role}
      source={source}
      character={character}
      config={null}
      fixedLod={lod}
    />
  );
}

/** All three levels on one rig, following the scene's detail level (the care-home wing). */
function LeveledFigure({ id, role, source, config }: HumanFigureProps & { config: LodConfig }) {
  const character = characterFor(id, role);
  const g0 = useHumanGltf(character, 'lod0');
  const g1 = useHumanGltf(character, 'lod1');
  const g2 = useHumanGltf(character, 'lod2');
  const rig = useMemo(
    () =>
      buildHumanRig([
        { lod: 'lod0', scene: g0.scene, clips: g0.animations },
        { lod: 'lod1', scene: g1.scene, clips: g1.animations },
        { lod: 'lod2', scene: g2.scene, clips: g2.animations },
      ]),
    [g0, g1, g2],
  );
  return (
    <FigureDriver
      rig={rig}
      clips={g0.animations}
      role={role}
      source={source}
      character={character}
      config={config}
      fixedLod="lod0"
    />
  );
}

interface Motion {
  clip: ClipName | null;
  yaw: number;
  speed: number;
  lastX: number;
  lastY: number;
  warm: number;
  shown: boolean;
  level: DetailLevel;
  lod: Lod | null;
}

interface DriverProps {
  rig: HumanRig;
  /** The clips of the rig's first level (the recorded pose samples them). */
  clips: readonly AnimationClip[];
  role: Role;
  source: () => PersonFrame | null;
  character: ReturnType<typeof characterFor>;
  /** Follow this scene detail config; null shows `fixedLod` only. */
  config: LodConfig | null;
  fixedLod: Lod;
}

function FigureDriver({ rig, clips, role, source, character, config, fixedLod }: DriverProps) {
  const poser = useMemo(() => createBodyPoser(rig.root, clips), [rig, clips]);
  const camera = useThree((s) => s.camera);
  const viewportH = useThree((s) => s.size.height);
  useEffect(
    () => () => {
      rig.mixer.stopAllAction();
      rig.mixer.uncacheRoot(rig.root);
    },
    [rig],
  );
  const gait = HUMANS[character].gait;
  const scratch = useMemo(() => new Float32Array(3), []);
  const motion = useRef<Motion>({
    clip: null,
    yaw: 0,
    speed: 0,
    lastX: NaN,
    lastY: NaN,
    warm: WARM_FRAMES,
    shown: false,
    level: 2,
    lod: null,
  });

  const play = (next: ClipName) => {
    const m = motion.current;
    const to = rig.actions.get(next);
    if (!to) return;
    to.reset();
    to.setEffectiveTimeScale(1);
    to.setEffectiveWeight(1);
    const from = m.clip ? rig.actions.get(m.clip) : undefined;
    if (from && from !== to && m.shown) to.crossFadeFrom(from, CROSSFADE_S, false);
    else if (from && from !== to) from.stop();
    to.play();
    m.clip = next;
  };

  const selectLod = () => {
    const m = motion.current;
    let lod = fixedLod;
    if (config) {
      m.level = chooseLevel(pxPerMetre(camera, viewportH), m.level, config);
      lod = lodForLevel(m.level);
    }
    if (lod !== m.lod) {
      showLod(rig, lod);
      m.lod = lod;
    }
  };

  // The duvet of the bed this person is on (vigil-body duvet; ./duvet.ts):
  // draped from this figure's own skinned body when the bed, the clip, the
  // cover, the place or the stature changes, then breathed every frame by
  // its linear fields; shown only with a cover the recorded frame carries.
  const bedsScene = useContext(BedsContext);
  const duvetGroup = useMemo(() => new Group(), []);
  const duvet = useRef<{ key: string; mesh: Mesh; drape: DuvetDrape } | null>(null);
  const probe = useMemo(() => new Float32Array(3), []);
  useEffect(
    () => () => {
      duvet.current?.mesh.geometry.dispose();
    },
    [],
  );
  const drapeOver = (person: PersonFrame) => {
    const i = bedIndexOf(bedsScene.beds, person);
    const bed = bedsScene.beds[i];
    // Only a cover the recording carries (the recorder writes it where the
    // camera drew a duvet); a frame without one shows none, never a default.
    if (!bed || person.duvet === undefined || person.duvet === 'Auto') {
      duvetGroup.visible = false;
      return;
    }
    const cover = coverOf(person.truthState, person.duvet);
    const clip = clipForPerson(person.truthState, role, person.lyingSide, person.posture);
    const layers = person.body ? person.body.layers : [{ clip, weight: 1 }];
    const scale = person.body?.scale ?? 1;
    const key = [i, cover, layers.map((l) => `${l.clip}:${l.weight.toFixed(2)}`).join(','), person.position.map((x) => x.toFixed(2)).join(','), rig.root.rotation.y.toFixed(2), scale].join('|');
    const chest = person.body ? person.body.breathChestM : person.breathM;
    const abdomen = person.body ? person.body.breathAbdomenM : (person.breathAbdomenM ?? 0);
    if (duvet.current?.key !== key) {
      const root = rig.root;
      const at = root.position.clone();
      const bodyAt = (c: number, a: number) => {
        if (person.body) poser.apply({ ...person.body, breathChestM: c, breathAbdomenM: a });
        else poser.breathe(c, a);
        writeSceneVec(probe, 0, person.position[0], person.position[1], person.supportHeightM + supportLift(character, layers, c, a));
        root.position.fromArray(probe);
        return rigBody(root);
      };
      const drape = drapeDuvet(bed, cover, bodyAt);
      // Back to this frame's pose.
      if (person.body) poser.apply(person.body);
      else poser.breathe(chest, abdomen);
      root.position.copy(at);
      root.updateMatrixWorld(true);
      duvet.current?.mesh.geometry.dispose();
      duvetGroup.clear();
      const mesh = duvetMesh(drape);
      duvetGroup.add(mesh);
      duvet.current = { key, mesh, drape };
    }
    const d = duvet.current;
    if (!d) return;
    breatheDuvet(d.mesh, d.drape, chest, abdomen);
    duvetGroup.visible = true;
  };

  useFrame((_, dt) => {
    const m = motion.current;
    const root = rig.root;
    if (m.warm > 0) {
      // Upload every level once: drawn below the floor with all levels shown.
      m.warm -= 1;
      root.visible = true;
      root.position.set(0, WARM_DEPTH_M, 0);
      showAllLods(rig);
      m.lod = null;
      if (!m.clip) play(clipFor('Standing', role));
      rig.mixer.update(0);
      return;
    }
    const person = source();
    if (!person) {
      root.visible = false;
      duvetGroup.visible = false;
      m.shown = false;
      m.lastX = Number.NaN;
      return;
    }
    selectLod();
    const [px, py] = person.position;
    // Ground speed from the interpolated positions; a seek is not a walk.
    if (Number.isFinite(m.lastX) && dt > 0) {
      const measured = Math.hypot(px - m.lastX, py - m.lastY) / dt;
      m.speed = smoothSpeed(m.speed, measured, dt, SPEED_TAU_S, JUMP_MPS);
    }
    m.lastX = px;
    m.lastY = py;

    // The breathing support lift (vigil-body pose::evaluate's rule).
    const lift = person.body
      ? supportLift(character, person.body.layers, person.body.breathChestM, person.body.breathAbdomenM)
      : supportLift(
          character,
          [{ clip: clipForPerson(person.truthState, role, person.lyingSide, person.posture), weight: 1 }],
          person.breathM,
          person.breathAbdomenM ?? 0,
        );
    writeSceneVec(scratch, 0, px, py, person.supportHeightM + lift);
    root.position.fromArray(scratch);

    if (person.body) {
      // The recorded body: the pose the ceiling camera renderer drew.
      if (m.clip) {
        rig.mixer.stopAllAction();
        m.clip = null;
      }
      m.yaw = figureYaw(person.body.yawRad);
      root.rotation.y = m.yaw;
      root.scale.setScalar(person.body.scale);
      poser.apply(person.body);
      root.visible = true;
      m.shown = true;
      drapeOver(person);
      return;
    }

    const targetYaw = figureYaw(person.yawRad);
    m.yaw = m.shown ? dampAngle(m.yaw, targetYaw, TURN_RATE, dt) : targetYaw;
    root.rotation.y = m.yaw;
    root.scale.setScalar(1);

    const clip = clipForPerson(person.truthState, role, person.lyingSide, person.posture);
    if (clip !== m.clip) play(clip);
    if (WALK_CLIPS.has(clip)) {
      const action = rig.actions.get(clip);
      if (action) action.timeScale = walkTimeScale(m.speed, gait[clip]);
    }
    root.visible = true;
    m.shown = true;
    rig.mixer.update(dt);

    poser.breathe(person.breathM, person.breathAbdomenM ?? 0);
    drapeOver(person);
  });

  return (
    <>
      <primitive object={rig.root} />
      <primitive object={duvetGroup} />
    </>
  );
}
