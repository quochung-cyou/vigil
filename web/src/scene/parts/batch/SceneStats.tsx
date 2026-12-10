/**
 * Opt-in triangle accounting (`?sceneStats=1`): every REPORT_EVERY_S seconds
 * it logs, through console.warn (the line the probe collects), the scene's
 * triangles by category (sceneStats.ts) with the playback time, so a run can
 * tell where the GPU's geometry load comes from in each view. Off by
 * default: renders nothing and does no work.
 */
import { useFrame, useThree } from '@react-three/fiber';
import { useMemo, useRef } from 'react';
import { currentTime } from '@/data/store/playbackStore';
import { pxPerMetre } from './lod';
import { sceneStatsRequested, sceneTriangles, statsRows } from './sceneStats';

const REPORT_EVERY_S = 4;
/** Rows per report line (each line stays short enough for the probe's log). */
const ROWS = 5;

const k = (n: number) => `${(n / 1000).toFixed(1)}k`;

export function SceneStats() {
  const enabled = useMemo(
    () => sceneStatsRequested(window.location.hash, window.location.search),
    [],
  );
  const scene = useThree((s) => s.scene);
  const camera = useThree((s) => s.camera);
  const height = useThree((s) => s.size.height);
  const last = useRef(-Infinity);
  useFrame(({ clock }) => {
    if (!enabled || clock.elapsedTime - last.current < REPORT_EVERY_S) return;
    last.current = clock.elapsedTime;
    const rows = statsRows(sceneTriangles(scene));
    // Playback time and the camera's scale (lod.ts), to tell the views apart.
    const t = `${currentTime().toFixed(0)} px/m=${pxPerMetre(camera, height).toFixed(0)}`;
    for (let i = 0; i < rows.length; i += ROWS) {
      const line = rows
        .slice(i, i + ROWS)
        .map(([name, s]) => `${name}=${k(s.tris)}/${k(s.casterTris)}`)
        .join(' ');
      console.warn(`scene-stats t=${t} [${i / ROWS}] ${line}`);
    }
  });
  return null;
}
