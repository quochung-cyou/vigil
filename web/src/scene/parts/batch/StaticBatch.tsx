/**
 * Draws its children as a few merged meshes (staticBatch.ts): after they
 * mount, and before the first frame, meshes that share a material and render
 * flags are merged and the originals hidden (never uploaded to the GPU).
 * Children must stay put afterwards; subtrees that move, toggle or re-shape
 * carry `userData={{ noBatch: true }}` and are drawn as they are. `version`
 * rebuilds the batches when the content changes (e.g. a new layout); nothing
 * runs per frame or per view change. Merged geometry is disposed on unmount.
 *
 * Under a BatchLodContext provider the batches are built at three detail
 * levels (full detail per spatial cell, the reduced levels whole) and one level is
 * shown per frame from the camera's scale (lod.ts). Switching only toggles
 * visibility: every level is drawn once in the first frame after a build
 * (culling off), so its buffers are on the GPU before any switch.
 */
import { useFrame, useThree } from '@react-three/fiber';
import { useContext, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import type { Group, Mesh } from 'three';
import { chooseLevel, pxPerMetre, type LodConfig } from './lod';
import { BatchLodContext } from './lodContext';
import type { DetailLevel } from './lodGeometry';
import { buildBatches, buildLodBatches, type LodBatches } from './staticBatch';

export function StaticBatch({ children, version }: { children: ReactNode; version: unknown }) {
  const lod = useContext(BatchLodContext);
  return lod ? (
    <LodStaticBatch version={version} lod={lod}>
      {children}
    </LodStaticBatch>
  ) : (
    <PlainStaticBatch version={version}>{children}</PlainStaticBatch>
  );
}

function PlainStaticBatch({ children, version }: { children: ReactNode; version: unknown }) {
  const root = useRef<Group>(null);
  const [batches, setBatches] = useState<readonly Mesh[]>([]);
  useLayoutEffect(() => {
    const g = root.current;
    if (!g) return undefined;
    g.updateWorldMatrix(true, true);
    const { meshes, sources } = buildBatches(g);
    for (const s of sources) s.visible = false;
    setBatches(meshes);
    return () => {
      for (const s of sources) s.visible = true;
      for (const m of meshes) m.geometry.dispose();
    };
  }, [version]);
  return (
    <group>
      <group ref={root}>{children}</group>
      {batches.map((m) => (
        <primitive key={m.uuid} object={m} />
      ))}
    </group>
  );
}

function LodStaticBatch({
  children,
  version,
  lod,
}: {
  children: ReactNode;
  version: unknown;
  lod: LodConfig;
}) {
  const root = useRef<Group>(null);
  const levels = [useRef<Group>(null), useRef<Group>(null), useRef<Group>(null)] as const;
  const [batches, setBatches] = useState<LodBatches | null>(null);
  const level = useRef<DetailLevel>(2);
  const warm = useRef(false);
  const restoreCulling = useRef(false);
  const camera = useThree((s) => s.camera);
  const height = useThree((s) => s.size.height);
  // Every batch mesh, listed once per build (the frame loop allocates nothing).
  const all = useMemo(
    () => (batches ? [...batches.high, ...batches.mid, ...batches.far] : []),
    [batches],
  );

  useLayoutEffect(() => {
    const g = root.current;
    if (!g) return undefined;
    g.updateWorldMatrix(true, true);
    // Content given as an object (a layout) is the same content when mounted again: its merged
    // geometry is kept for the session (re-entering the care home does not merge it again).
    const key = typeof version === 'object' && version !== null ? version : undefined;
    const built = buildLodBatches(g, lod.cellM, key);
    for (const s of built.sources) s.visible = false;
    warm.current = true;
    setBatches(built);
    return () => {
      for (const s of built.sources) s.visible = true;
      built.dispose();
    };
  }, [version, lod.cellM]);

  useFrame(() => {
    if (!batches) return;
    const [high, mid, far] = [levels[0].current, levels[1].current, levels[2].current];
    if (!high || !mid || !far) return;
    if (warm.current) {
      // Upload every level once: draw all of them this frame, unculled.
      warm.current = false;
      restoreCulling.current = true;
      for (const m of all) {
        m.userData.culled = m.frustumCulled;
        m.frustumCulled = false;
      }
      high.visible = mid.visible = far.visible = true;
      return;
    }
    if (restoreCulling.current) {
      restoreCulling.current = false;
      for (const m of all) m.frustumCulled = m.userData.culled !== false;
    }
    level.current = chooseLevel(pxPerMetre(camera, height), level.current, lod);
    high.visible = level.current === 0;
    mid.visible = level.current === 1;
    far.visible = level.current === 2;
  });

  return (
    <group>
      <group ref={root}>{children}</group>
      {(['high', 'mid', 'far'] as const).map((name, i) => (
        <group key={name} ref={levels[i]} visible={false}>
          {batches?.[name].map((m) => <primitive key={m.uuid} object={m} />)}
        </group>
      ))}
    </group>
  );
}
