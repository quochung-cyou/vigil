/** Canvas drawing of the robot's view from above: planning grid, walls, scan, path, robot. */
import type { Layout, NavMap, RobotState } from '@/data/contract';
import type { LidarScan } from '@/data/derive/lidar';
import type { MapTransform } from './mapTransform';

export interface LidarMapInput {
  layout: Layout;
  nav: { map: NavMap; cells: Uint8Array } | null;
  scan: LidarScan | null;
  robot: RobotState | null;
  robotRadius: number;
  /** CSS-pixel size of the map. */
  width: number;
  height: number;
  /** The nav grid pre-rendered once (see drawNavCells); drawn instead of the cells. */
  navLayer?: CanvasImageSource | null;
}

const COLORS = {
  occupied: 'rgba(155, 123, 255, 0.22)',
  wall: 'rgba(240, 239, 236, 0.55)',
  ray: 'rgba(255, 107, 143, 0.10)',
  hit: '#ff6b8f',
  path: '#ffaa2b',
  robot: '#ebe5dc',
};

/** The occupied cells of the planning grid (static: draw once into a layer). */
export function drawNavCells(
  ctx: CanvasRenderingContext2D,
  tf: MapTransform,
  nav: { map: NavMap; cells: Uint8Array },
): void {
  const { map, cells } = nav;
  const s = map.res * tf.scale;
  ctx.fillStyle = COLORS.occupied;
  for (let i = 0; i < cells.length; i++) {
    if (!cells[i]) continue;
    const cx = i % map.w;
    const cy = Math.floor(i / map.w);
    const [px, py] = tf.toPx([map.origin[0] + cx * map.res, map.origin[1] + (cy + 1) * map.res]);
    ctx.fillRect(px, py, s + 0.5, s + 0.5);
  }
}

export function drawLidarMap(
  ctx: CanvasRenderingContext2D,
  tf: MapTransform,
  input: LidarMapInput,
): void {
  const { layout, nav, scan, robot } = input;
  if (input.navLayer) ctx.drawImage(input.navLayer, 0, 0, input.width, input.height);
  else if (nav) drawNavCells(ctx, tf, nav);
  ctx.strokeStyle = COLORS.wall;
  ctx.lineWidth = 1.5;
  for (const w of layout.walls) {
    const [ax, ay] = tf.toPx(w.a);
    const [bx, by] = tf.toPx(w.b);
    ctx.beginPath();
    ctx.moveTo(ax, ay);
    ctx.lineTo(bx, by);
    ctx.stroke();
  }
  if (scan) {
    const [ox, oy] = tf.toPx([scan.origin[0], scan.origin[1]]);
    ctx.strokeStyle = COLORS.ray;
    ctx.lineWidth = 1;
    ctx.beginPath();
    for (const [x, y] of scan.hits) {
      const [hx, hy] = tf.toPx([x, y]);
      ctx.moveTo(ox, oy);
      ctx.lineTo(hx, hy);
    }
    ctx.stroke();
    ctx.fillStyle = COLORS.hit;
    for (const [x, y] of scan.hits) {
      const [hx, hy] = tf.toPx([x, y]);
      ctx.fillRect(hx - 1, hy - 1, 2, 2);
    }
  }
  if (robot) {
    if (robot.path.length > 0) {
      ctx.strokeStyle = COLORS.path;
      ctx.lineWidth = 2;
      ctx.beginPath();
      [robot.position, ...robot.path].forEach((p, i) => {
        const [x, y] = tf.toPx(p);
        if (i === 0) ctx.moveTo(x, y);
        else ctx.lineTo(x, y);
      });
      ctx.stroke();
    }
    const [rx, ry] = tf.toPx(robot.position);
    const r = input.robotRadius * tf.scale;
    ctx.fillStyle = COLORS.robot;
    ctx.beginPath();
    ctx.arc(rx, ry, r, 0, Math.PI * 2);
    ctx.fill();
    ctx.strokeStyle = '#141413';
    ctx.lineWidth = 2;
    ctx.beginPath();
    ctx.moveTo(rx, ry);
    ctx.lineTo(rx + Math.cos(robot.yawRad) * r, ry - Math.sin(robot.yawRad) * r);
    ctx.stroke();
  }
}
