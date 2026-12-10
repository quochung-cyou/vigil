/**
 * The objects the robot found, in the mapping scene's map frame: each one's
 * own depth points appear when the robot first saw it, and when the run
 * classifies it they give way to the furniture model of its kind (the
 * shared furniture library, scene/furniture) at its measured pose and
 * size. Objects the robot is unsure of are amber and ask "bed or sofa?";
 * an unmeasured height is said so. Without a replay (the map alone) every
 * object stands as classified.
 *
 * A child of MappingScene (same frame, same clock). One clock read per
 * frame drives visibility, opacity and the models' rise: no React render
 * during playback, except once per object when its label appears.
 */
import { useFrame } from '@react-three/fiber';
import { useEffect, useMemo, useRef, useState } from 'react';
import {
  BufferAttribute,
  BufferGeometry,
  type Group,
  LineBasicMaterial,
  LineDashedMaterial,
  PointsMaterial,
} from 'three';
import type {
  Furniture,
  FurnitureKind,
  MappedFurniture,
  ReplayObject,
  SiteMap,
} from '@/data/contract';
import { centroid } from '@/lib/geometry2d';
import type { Vec2 } from '@/lib/vec';
import { toScene, yawToScene } from '@/scene/coords';
import { FURNITURE_MODELS } from '@/scene/furniture/models';
import {
  inferOrientation,
  orientation,
  type OrientationSpace,
} from '@/scene/furniture/orientation';
import { SceneFrameContext, type SceneFrameRef } from '@/scene/frame/sceneFrameContext';
import { StageLabel } from '@/scene/labels/LabelLayer';
import type { ClockSource } from './MappingScene';
import { needsConfirmation, objectCaption, objectTitle, ROOM_WORDS } from './objectWords';
import type { ReplayData } from './replayFormat';

/** Seconds an object takes to turn from its points into its model [D]: long enough to see, short in a 10 min run. */
export const MORPH_S = 1.5;

const TONE = {
  sure: '#8fe3b5',
  unsure: '#ffb02e',
  selected: '#ffffff',
};

/** Points of one object kept at most [D]: enough to read its shape, light on the GPU. */
const MAX_POINTS = 4000;

export interface MappedObjectsProps {
  map: SiteMap;
  /** The run: the objects' timing and the depth points. Null: the map alone, every object classified. */
  replay: { data: ReplayData; clock: ClockSource } | null;
  /** Staff answers by furniture id: the kind they confirmed or chose, or null (not furniture). */
  answers?: ReadonlyMap<string, FurnitureKind | null>;
  selected?: string | null;
  onSelect?: (id: string) => void;
}

/** The front the robot measured (MAPPING's convention), else the one inferred from the room. */
function orientationOf(f: Furniture, measured: boolean, space: OrientationSpace) {
  if (!measured) return inferOrientation(f, space);
  // Seats face local −y; a bed's head is at local −x, so its foot (the models' front) at +x.
  const front: Vec2 = f.kind === 'Bed' ? [1, 0] : [0, -1];
  return orientation(f, front);
}

/** Indices of the depth points inside an object's footprint, up to just above its top. */
function pointsOf(data: ReplayData, f: Furniture): Float32Array {
  const [sx, sy, sz] = f.sizeM;
  const c = Math.cos(-f.yawRad);
  const s = Math.sin(-f.yawRad);
  const out: number[] = [];
  const n = data.depthT.length;
  for (let i = 0; i < n && out.length < MAX_POINTS * 3; i++) {
    const x = (data.depthXYZ[3 * i] ?? 0) - f.position[0];
    const y = (data.depthXYZ[3 * i + 1] ?? 0) - f.position[1];
    const z = data.depthXYZ[3 * i + 2] ?? 0;
    const lx = c * x - s * y;
    const ly = s * x + c * y;
    if (
      Math.abs(lx) <= sx / 2 + 0.04 &&
      Math.abs(ly) <= sy / 2 + 0.04 &&
      z > 0.03 &&
      z <= sz + 0.12
    ) {
      const p = toScene([x + f.position[0], y + f.position[1]], z);
      out.push(p[0], p[1], p[2]);
    }
  }
  return new Float32Array(out);
}

/**
 * The furniture models read the world frame (a lamp's glow follows the room
 * light); a robot's map has no simulated world, so they see none.
 */
const NO_WORLD: SceneFrameRef = { current: null };

export function MappedObjects({ map, replay, answers, selected, onSelect }: MappedObjectsProps) {
  const space = useMemo<OrientationSpace>(
    () => ({ walls: map.walls, furniture: map.furniture.map((f) => f.item), rooms: map.rooms }),
    [map],
  );
  const timing = useMemo(
    () => new Map((replay?.data.manifest.objects ?? []).map((o) => [o.id, o])),
    [replay],
  );
  return (
    <SceneFrameContext.Provider value={NO_WORLD}>
      {map.furniture.map((f) => {
        const answer = answers?.has(f.item.id) ? (answers.get(f.item.id) ?? null) : undefined;
        if (answer === null) return null;
        return (
          <MappedObject
            key={f.item.id}
            f={f}
            o={timing.get(f.item.id) ?? null}
            kind={answer ?? f.item.kind}
            answered={answer !== undefined}
            space={space}
            replay={replay}
            selected={selected === f.item.id}
            onSelect={onSelect}
          />
        );
      })}
    </SceneFrameContext.Provider>
  );
}

function MappedObject({
  f,
  o,
  kind,
  answered,
  space,
  replay,
  selected,
  onSelect,
}: {
  f: MappedFurniture;
  o: ReplayObject | null;
  kind: FurnitureKind;
  answered: boolean;
  space: OrientationSpace;
  replay: MappedObjectsProps['replay'];
  selected: boolean;
  onSelect?: (id: string) => void;
}) {
  const item = useMemo(() => ({ ...f.item, kind }), [f.item, kind]);
  const facing = useMemo(
    () => orientationOf(item, o?.frontMeasured ?? false, space),
    [item, o, space],
  );
  const unsure = !answered && needsConfirmation(f, o);
  const tone = selected ? TONE.selected : unsure ? TONE.unsure : TONE.sure;
  const Model = FURNITURE_MODELS[kind];
  const seenAt = replay ? (o?.firstSeenS ?? replay.data.manifest.durationS) : 0;
  const classifiedAt = replay ? (o?.classifiedS ?? replay.data.manifest.durationS) : 0;

  const built = useMemo(() => {
    const [sx, sy, sz] = f.item.sizeM;
    const corners = [
      [-sx / 2, -sy / 2],
      [sx / 2, -sy / 2],
      [sx / 2, sy / 2],
      [-sx / 2, sy / 2],
      [-sx / 2, -sy / 2],
    ];
    // Outline in the item's local frame, scene axes (x, up, -y).
    const ring = (z: number) =>
      new Float32Array(corners.flatMap(([x, y]) => [x ?? 0, z, -(y ?? 0)]));
    const floor = new BufferGeometry();
    floor.setAttribute('position', new BufferAttribute(ring(0.012), 3));
    const top = new BufferGeometry();
    top.setAttribute('position', new BufferAttribute(ring(sz), 3));
    const pts =
      replay && replay.data.depthT.length ? pointsOf(replay.data, f.item) : new Float32Array();
    const cloud = new BufferGeometry();
    cloud.setAttribute('position', new BufferAttribute(pts, 3));
    return {
      floor,
      top,
      cloud,
      line: new LineBasicMaterial({ color: tone, transparent: true }),
      dashed: new LineDashedMaterial({
        color: tone,
        dashSize: 0.06,
        gapSize: 0.05,
        transparent: true,
      }),
      dots: new PointsMaterial({ color: tone, size: 0.03, transparent: true, depthWrite: false }),
    };
  }, [f.item, replay, tone]);
  useEffect(
    () => () => {
      built.floor.dispose();
      built.top.dispose();
      built.cloud.dispose();
      built.line.dispose();
      built.dashed.dispose();
      built.dots.dispose();
    },
    [built],
  );

  const outline = useRef<Group>(null);
  const model = useRef<Group>(null);
  const cloud = useRef<Group>(null);
  const [labelled, setLabelled] = useState(replay === null);
  useFrame(() => {
    const t = replay ? replay.clock.current : Infinity;
    const k = Math.max(0, Math.min(1, (t - classifiedAt) / MORPH_S));
    if (outline.current) outline.current.visible = t >= seenAt;
    if (cloud.current) cloud.current.visible = t >= seenAt && k < 1;
    built.dots.opacity = 1 - k;
    if (model.current) {
      model.current.visible = k > 0;
      // The model rises from the floor as its points fade (scene y is up).
      model.current.scale.y = 1 - (1 - k) ** 3 || 0.001;
    }
    const show = t >= classifiedAt;
    if (show !== labelled) setLabelled(show);
  });

  const [x, y] = f.item.position;
  return (
    <group
      onClick={(e) => {
        if (!onSelect) return;
        e.stopPropagation();
        onSelect(f.item.id);
      }}
    >
      <group position={toScene(f.item.position)} rotation={[0, yawToScene(f.item.yawRad), 0]}>
        <group ref={outline}>
          <lineLoop geometry={built.floor} material={built.line} />
          {f.heightMeasured ? null : (
            <lineLoop
              geometry={built.top}
              material={built.dashed}
              onUpdate={(l) => l.computeLineDistances()}
            />
          )}
        </group>
        <group ref={model}>
          <group rotation={[0, facing.canonicalYaw, 0]}>
            <Model w={facing.width} d={facing.depth} h={facing.height} />
          </group>
        </group>
      </group>
      <group ref={cloud}>
        <points geometry={built.cloud} material={built.dots} frustumCulled={false} />
      </group>
      {labelled ? (
        <StageLabel
          position={[x, y, f.item.sizeM[2] + 0.2]}
          title={objectTitle(kind, f, unsure)}
          caption={objectCaption(f)}
          tone={unsure ? 'alert' : selected ? 'accent' : 'default'}
          priority={unsure ? 3 : 1}
          pinned={selected}
        />
      ) : null}
    </group>
  );
}

/**
 * The rooms the robot segmented, named by what it found in them (a bed:
 * bedroom); unnamed ones ask to be named. The product segments rooms once,
 * at the end of the run, so with a replay they appear then.
 */
export function MappedRooms({
  map,
  replay,
  names,
}: {
  map: SiteMap;
  replay: MappedObjectsProps['replay'];
  /** Staff's names by room id, when they gave one. */
  names?: ReadonlyMap<string, string>;
}) {
  const end = replay ? replay.data.manifest.durationS : 0;
  const [shown, setShown] = useState(replay === null);
  useFrame(() => {
    const show = (replay ? replay.clock.current : Infinity) >= end;
    if (show !== shown) setShown(show);
  });
  if (!shown) return null;
  return map.rooms.map((r) => {
    const [x, y] = centroid(r.polygon);
    const named = names?.get(r.id) ?? (r.kind ? ROOM_WORDS[r.kind] : null);
    return (
      <StageLabel
        key={r.id}
        position={[x, y, 0.05]}
        title={named ?? 'Room to name'}
        caption={`${r.areaM2.toFixed(1)} m²`}
        tone={named ? 'muted' : 'alert'}
        priority={2}
      />
    );
  });
}
