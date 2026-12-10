/**
 * The robot's own map of the night: its inflated planning grid (violet),
 * the walls, the latest LiDAR scan (rays and returns) and its planned path.
 */
import { useEffect, useMemo, useRef } from 'react';
import { latestScan, scanFrames } from '@/data/derive/lidar';
import { decodeNavMap } from '@/data/derive/navMap';
import { useFeedStore } from '@/data/store/feedStore';
import { usePlaybackTime } from '@/data/store/hooks';
import { boundsOf } from '@/lib/geometry2d';
import { formatNumber, formatSpeed } from '@/lib/format';
import { EmptyState } from '@/ui/EmptyState';
import { drawLidarMap, drawNavCells } from './drawLidarMap';
import { mapTransform } from './mapTransform';
import styles from './pov.module.css';

const W = 328;
const H = 176;

export function LidarPov() {
  const world = useFeedStore((s) => s.world);
  const feed = useFeedStore((s) => s.feed);
  const range = useFeedStore((s) => s.range);
  const t = usePlaybackTime(0.1);
  const canvas = useRef<HTMLCanvasElement>(null);
  const spec = world?.lidarSpec ?? null;
  const nav = useMemo(() => {
    const map = world?.navMap;
    if (!map) return null;
    try {
      return { map, cells: decodeNavMap(map) };
    } catch {
      return null;
    }
  }, [world?.navMap]);
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const scans = useMemo(() => scanFrames(feed?.frames ?? []), [feed, range]);
  const scan = spec ? latestScan(scans, spec, t, spec.scanIntervalS * 1.5) : null;
  const robot = feed?.frameAt(t)?.robot ?? null;

  const tf = useMemo(
    () =>
      world ? mapTransform(boundsOf(world.layout.rooms.flatMap((r) => r.polygon)), W, H, 8) : null,
    [world],
  );
  // The planning grid never changes: render it once and blit it on every redraw.
  const navLayer = useMemo(() => {
    if (!nav || !tf) return null;
    const dpr = window.devicePixelRatio || 1;
    const layer = document.createElement('canvas');
    layer.width = W * dpr;
    layer.height = H * dpr;
    const ctx = layer.getContext('2d');
    if (!ctx) return null;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    drawNavCells(ctx, tf, nav);
    return layer;
  }, [nav, tf]);

  useEffect(() => {
    const el = canvas.current;
    const ctx = el?.getContext('2d');
    if (!el || !ctx || !world || !tf) return;
    const dpr = window.devicePixelRatio || 1;
    if (el.width !== W * dpr) {
      el.width = W * dpr;
      el.height = H * dpr;
    }
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, W, H);
    drawLidarMap(ctx, tf, {
      layout: world.layout,
      nav,
      navLayer,
      scan,
      robot,
      robotRadius: world.robot.baseDiameterM / 2,
      width: W,
      height: H,
    });
  }, [world, tf, nav, navLayer, scan, robot]);

  if (!world || !spec)
    return <EmptyState compact icon="robot" title="No LiDAR data in this recording" />;
  const returns = scan?.hits.length ?? 0;
  return (
    <div className={styles.pov}>
      <canvas
        ref={canvas}
        className={styles.map}
        style={{ width: W, height: H }}
        role="img"
        aria-label={`Top-down robot map with ${returns} LiDAR returns`}
      />
      <div className={styles.stats}>
        <span>
          <strong>{returns}</strong> returns
        </span>
        <span>
          <strong>{formatNumber(spec.lidarAngleStepDeg, 2)}°</strong> step
        </span>
        <span>
          <strong>{formatNumber(spec.lidarMountHeightM, 2)} m</strong> plane
        </span>
        <span>
          <strong>{formatSpeed(robot?.linearSpeedMS ?? 0)}</strong> m/s
        </span>
      </div>
    </div>
  );
}
