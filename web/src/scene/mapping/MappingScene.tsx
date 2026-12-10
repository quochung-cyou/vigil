/**
 * The robot's onboarding mapping run in 3D: the robot drives on its own
 * pose estimate, its LiDAR points appear as it measured them and settle
 * into the occupancy map, and when the scan ends the structure it derived
 * (walls, doors, furniture boxes, proposed zones) rises out of the map.
 * With the depth camera: its new-surface points accumulate, and the fused
 * 3D surface grows as it was first seen. More layers (the onboarding
 * step's objects and labels) render as children in the same frame and clock.
 *
 * Everything is in the robot's map frame (origin: the robot on its dock
 * when mapping began). All objects stay mounted; one clock ref (seconds
 * into the run) drives uniforms, visibility and opacity in useFrame, so
 * playback never re-renders React, allocates or compiles.
 */
import { useFrame, useThree } from '@react-three/fiber';
import { useEffect, useMemo, useRef, type ReactNode } from 'react';
import {
  BoxGeometry,
  BufferAttribute,
  BufferGeometry,
  DoubleSide,
  EdgesGeometry,
  type Group,
  LineBasicMaterial,
  type Material,
  MeshBasicMaterial,
  Shape,
  ShapeGeometry,
} from 'three';
import type { SiteMap } from '@/data/contract';
import { StageCameraRig } from '@/scene/camera/StageCameraRig';
import { FLOOR_ROTATION, toScene } from '@/scene/coords';
import { Robot } from '@/scene/robot/Robot';
import type { RobotPose } from '@/scene/robot/robotPose';
import { gridMaterial, gridTextures, pointsMaterial, surfaceMaterial } from './revealMaterials';
import {
  decodeOccupancy,
  knownCorners,
  poseAt,
  replayGrid,
  type GridData,
  type MeshData,
  type ReplayData,
} from './replayFormat';

/** Seconds of playback the structure takes to rise after the scan ends. */
export const STRUCTURE_REVEAL_S = 6;

/** Seconds into the run, read every frame (a PlaybackClock). */
export interface ClockSource {
  readonly current: number;
}

export interface MappingSceneProps {
  /**
   * The run's replay. Absent: the map's final state from the SiteMap alone
   * (a robot's draft map reaches the cloud before its replay): the floor
   * from `map.occupancy` as all seen, the structure shown at once, no robot
   * or point clouds.
   */
  data?: ReplayData;
  map: SiteMap;
  /** The site map's mesh file, decoded (decodeMesh); absent without the depth camera. */
  mesh?: MeshData;
  /** Seconds into the run (beyond the run's duration: the structure reveal); absent: everything shown. */
  clock?: ClockSource;
  /** Draw the site map's furniture as edge boxes (default true; off when a child layer draws models). */
  furnitureBoxes?: boolean;
  /** More layers in the same map frame and clock (the onboarding step's objects, labels). */
  children?: ReactNode;
}

/** A clock past any run: every layer at its final state. */
const ALL_SEEN: ClockSource = { current: 1e6 };

const COLORS = {
  free: '#3b6f8f',
  occupied: '#d7f3ff',
  fresh: '#4fd8ff',
  settled: '#6b8fa6',
  wall: '#cfe6f2',
  item: '#ffd27a',
  zoneBedExit: '#ff9f6b',
  zoneBath: '#7fd1a8',
  zoneExit: '#c79bff',
  depthFresh: '#ffd27a',
  depthSettled: '#8a7f6a',
  surfaceFresh: '#9fe7ff',
  surfaceSettled: '#b9c6cf',
};

function MapGrid({ grid: g, clock }: { grid: GridData; clock: ClockSource }) {
  const { reveal, tex, w, h } = useMemo(() => {
    const t = gridTextures(g.state, g.time, g.w, g.h);
    return {
      reveal: gridMaterial(t.state, t.time, COLORS.free, COLORS.occupied),
      tex: t,
      w: g.w * g.res,
      h: g.h * g.res,
    };
  }, [g]);
  const material = reveal.material;
  useEffect(
    () => () => {
      tex.state.dispose();
      tex.time.dispose();
      reveal.material.dispose();
    },
    [tex, reveal],
  );
  useFrame(() => {
    reveal.now.value = clock.current;
  });
  const centre = toScene([g.origin[0] + w / 2, g.origin[1] + h / 2], 0.002);
  return (
    <mesh position={centre} rotation={FLOOR_ROTATION} material={material} renderOrder={1}>
      <planeGeometry args={[w, h]} />
    </mesh>
  );
}

function LidarCloud({ data, clock }: { data: ReplayData; clock: ClockSource }) {
  const dpr = useThree((s) => s.viewport.dpr);
  const { geometry, reveal } = useMemo(() => {
    const n = data.lidarT.length;
    const pos = new Float32Array(n * 3);
    const z = data.manifest.lidarHeightM;
    for (let i = 0; i < n; i++) {
      const s = toScene([data.lidarXY[2 * i] ?? 0, data.lidarXY[2 * i + 1] ?? 0], z);
      pos[3 * i] = s[0];
      pos[3 * i + 1] = s[1];
      pos[3 * i + 2] = s[2];
    }
    const geo = new BufferGeometry();
    geo.setAttribute('position', new BufferAttribute(pos, 3));
    geo.setAttribute('aTime', new BufferAttribute(data.lidarT, 1));
    return { geometry: geo, reveal: pointsMaterial(COLORS.fresh, COLORS.settled, dpr) };
  }, [data, dpr]);
  useEffect(
    () => () => {
      geometry.dispose();
      reveal.material.dispose();
    },
    [geometry, reveal],
  );
  useFrame(() => {
    reveal.now.value = clock.current;
  });
  return (
    <points geometry={geometry} material={reveal.material} renderOrder={2} frustumCulled={false} />
  );
}

/** The D435's new-surface points, each shown from its keyframe's time (the cloud accumulating). */
function DepthCloud({ data, clock }: { data: ReplayData; clock: ClockSource }) {
  const dpr = useThree((s) => s.viewport.dpr);
  const { geometry, reveal } = useMemo(() => {
    const n = data.depthT.length;
    const pos = new Float32Array(n * 3);
    for (let i = 0; i < n; i++) {
      const s = toScene(
        [data.depthXYZ[3 * i] ?? 0, data.depthXYZ[3 * i + 1] ?? 0],
        data.depthXYZ[3 * i + 2] ?? 0,
      );
      pos[3 * i] = s[0];
      pos[3 * i + 1] = s[1];
      pos[3 * i + 2] = s[2];
    }
    const geo = new BufferGeometry();
    geo.setAttribute('position', new BufferAttribute(pos, 3));
    geo.setAttribute('aTime', new BufferAttribute(data.depthT, 1));
    return { geometry: geo, reveal: pointsMaterial(COLORS.depthFresh, COLORS.depthSettled, dpr) };
  }, [data, dpr]);
  useEffect(
    () => () => {
      geometry.dispose();
      reveal.material.dispose();
    },
    [geometry, reveal],
  );
  useFrame(() => {
    reveal.now.value = clock.current;
  });
  return (
    <points geometry={geometry} material={reveal.material} renderOrder={2} frustumCulled={false} />
  );
}

/** The fused surface (the site map's mesh) growing as the depth camera saw it. */
function SurfaceGrowth({ mesh, clock }: { mesh: MeshData; clock: ClockSource }) {
  const { geometry, reveal } = useMemo(() => {
    const n = mesh.firstSeen.length;
    const pos = new Float32Array(n * 3);
    for (let i = 0; i < n; i++) {
      const s = toScene(
        [mesh.positions[3 * i] ?? 0, mesh.positions[3 * i + 1] ?? 0],
        mesh.positions[3 * i + 2] ?? 0,
      );
      pos[3 * i] = s[0];
      pos[3 * i + 1] = s[1];
      pos[3 * i + 2] = s[2];
    }
    const geo = new BufferGeometry();
    geo.setAttribute('position', new BufferAttribute(pos, 3));
    geo.setAttribute('aTime', new BufferAttribute(mesh.firstSeen, 1));
    geo.setIndex(new BufferAttribute(mesh.index, 1));
    geo.computeVertexNormals();
    return { geometry: geo, reveal: surfaceMaterial(COLORS.surfaceFresh, COLORS.surfaceSettled) };
  }, [mesh]);
  useEffect(
    () => () => {
      geometry.dispose();
      reveal.material.dispose();
    },
    [geometry, reveal],
  );
  useFrame(() => {
    reveal.now.value = clock.current;
  });
  return (
    <mesh geometry={geometry} material={reveal.material} renderOrder={1} frustumCulled={false} />
  );
}

/** The pose source the robot model reads every frame: one scratch object, no allocation. */
function makePoseSource(poses: Float32Array, clock: ClockSource): () => RobotPose {
  const tmp: [number, number, number] = [0, 0, 0];
  const pose: RobotPose = {
    position: [0, 0],
    yawRad: 0,
    neckM: 0,
    headPitchRad: 0,
    light: 'AmberPath',
    shutterOpen: false,
  };
  return () => {
    poseAt(poses, clock.current, tmp);
    pose.position[0] = tmp[0];
    pose.position[1] = tmp[1];
    pose.yawRad = tmp[2];
    return pose;
  };
}

function MappingRobot({ data, clock }: { data: ReplayData; clock: ClockSource }) {
  const source = useMemo(() => makePoseSource(data.poses, clock), [data.poses, clock]);
  return <Robot spec={data.manifest.robot} pose={source} />;
}

/** Opacity 0 → `to` over the reveal window starting `delay` s after the scan. */
function fade(clock: number, duration: number, delay: number, to: number): number {
  const k = (clock - duration - delay) / 1.2;
  return Math.max(0, Math.min(1, k)) * to;
}

function Structure({
  map,
  duration,
  clock,
  boxes,
}: {
  map: SiteMap;
  duration: number;
  clock: ClockSource;
  /** Draw the furniture as edge boxes (off when another layer draws models). */
  boxes: boolean;
}) {
  const group = useRef<Group>(null);
  const built = useMemo(() => {
    const wallH = 0.3;
    const wallMat = new MeshBasicMaterial({
      color: COLORS.wall,
      transparent: true,
      opacity: 0,
      depthWrite: false,
    });
    const itemMat = new LineBasicMaterial({ color: COLORS.item, transparent: true, opacity: 0 });
    const zoneMats: Record<string, MeshBasicMaterial> = {
      BedExit: new MeshBasicMaterial({
        color: COLORS.zoneBedExit,
        transparent: true,
        opacity: 0,
        side: DoubleSide,
        depthWrite: false,
      }),
      BathroomDoor: new MeshBasicMaterial({
        color: COLORS.zoneBath,
        transparent: true,
        opacity: 0,
        side: DoubleSide,
        depthWrite: false,
      }),
      ApartmentExit: new MeshBasicMaterial({
        color: COLORS.zoneExit,
        transparent: true,
        opacity: 0,
        side: DoubleSide,
        depthWrite: false,
      }),
    };
    const walls = map.walls.map((w) => {
      const dx = w.b[0] - w.a[0];
      const dy = w.b[1] - w.a[1];
      const len = Math.hypot(dx, dy);
      const mid: [number, number] = [(w.a[0] + w.b[0]) / 2, (w.a[1] + w.b[1]) / 2];
      return {
        id: w.id,
        geo: new BoxGeometry(len, wallH, w.thicknessM),
        pos: toScene(mid, wallH / 2),
        yaw: Math.atan2(dy, dx),
      };
    });
    const items = map.furniture.map((f) => {
      const it = f.item;
      const box = new BoxGeometry(it.sizeM[0], it.sizeM[2], it.sizeM[1]);
      const edges = new EdgesGeometry(box);
      box.dispose();
      return { id: it.id, geo: edges, pos: toScene(it.position, it.sizeM[2] / 2), yaw: it.yawRad };
    });
    const zones = map.zones.map((z) => {
      const s = new Shape();
      z.zone.polygon.forEach((p, i) => (i === 0 ? s.moveTo(p[0], p[1]) : s.lineTo(p[0], p[1])));
      return { id: z.zone.id, geo: new ShapeGeometry(s), mat: zoneMats[z.zone.kind] };
    });
    return { walls, items, zones, wallMat, itemMat, zoneMats };
  }, [map]);
  useEffect(
    () => () => {
      built.walls.forEach((w) => w.geo.dispose());
      built.items.forEach((i) => i.geo.dispose());
      built.zones.forEach((z) => z.geo.dispose());
      const mats: Material[] = [built.wallMat, built.itemMat, ...Object.values(built.zoneMats)];
      mats.forEach((m) => m.dispose());
    },
    [built],
  );
  useFrame(() => {
    const c = clock.current;
    built.wallMat.opacity = fade(c, duration, 0, 0.55);
    built.itemMat.opacity = fade(c, duration, 1.5, 1);
    for (const m of Object.values(built.zoneMats)) m.opacity = fade(c, duration, 3, 0.45);
    if (group.current) group.current.visible = c > duration;
  });
  return (
    <group ref={group} visible={false}>
      {built.walls.map((w) => (
        <mesh
          key={w.id}
          geometry={w.geo}
          material={built.wallMat}
          position={w.pos}
          rotation={[0, w.yaw, 0]}
          renderOrder={3}
        />
      ))}
      {boxes
        ? built.items.map((i) => (
            <lineSegments
              key={i.id}
              geometry={i.geo}
              material={built.itemMat}
              position={i.pos}
              rotation={[0, i.yaw, 0]}
              renderOrder={4}
            />
          ))
        : null}
      {built.zones.map((z) =>
        z.mat ? (
          <mesh
            key={z.id}
            geometry={z.geo}
            material={z.mat}
            position={[0, 0.01, 0]}
            rotation={FLOOR_ROTATION}
            renderOrder={5}
          />
        ) : null,
      )}
    </group>
  );
}

/**
 * Height of the framed box [D: as the care-home rig (wingCamera.FRAME_HEIGHT_M):
 * the furniture and the D435 surface stay in view].
 */
const FRAME_HEIGHT_M = 1.6;

/**
 * The stage kit's camera (apartment scale, the page's measured insets) on
 * what the robot mapped: the known cells, not the grid's unknown margin.
 */
function CameraSetup({ grid }: { grid: GridData }) {
  const frame = useMemo(() => knownCorners(grid, FRAME_HEIGHT_M), [grid]);
  return <StageCameraRig frame={frame} scale="apartment" />;
}

export function MappingScene({
  data,
  map,
  mesh,
  clock,
  furnitureBoxes = true,
  children,
}: MappingSceneProps) {
  const grid = useMemo(
    () => (data ? replayGrid(data) : decodeOccupancy(map.occupancy)),
    [data, map],
  );
  // Without a replay there is no run to play: everything at its final state.
  const shown = data ? (clock ?? ALL_SEEN) : ALL_SEEN;
  const duration = data ? data.manifest.durationS : 0;
  return (
    <>
      <CameraSetup grid={grid} />
      <ambientLight intensity={0.9} />
      <directionalLight position={[3, 8, 4]} intensity={1.2} />
      <MapGrid grid={grid} clock={shown} />
      {data ? <LidarCloud data={data} clock={shown} /> : null}
      {data && data.depthT.length > 0 ? <DepthCloud data={data} clock={shown} /> : null}
      {mesh ? <SurfaceGrowth mesh={mesh} clock={shown} /> : null}
      {data ? <MappingRobot data={data} clock={shown} /> : null}
      <Structure map={map} duration={duration} clock={shown} boxes={furnitureBoxes} />
      {children}
    </>
  );
}
