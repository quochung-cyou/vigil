/**
 * An organisation's care homes as lit miniatures at night, built from each
 * apartment's confirmed map document (its walls, rooms and windows, as
 * onboarding stored them) and lit by what the apartment reports. Pure model
 * and state logic (unit-tested); CareHomesScene draws it.
 *
 * Light, from the cloud's own views (never the simulator's truth):
 * - dark: no resident admitted (the care lens);
 * - pending: being set up or mapped (the onboarding lens, `onboardingLight`);
 * - alarm: an open alarm of Alarm severity;
 * - attention: an open alert, or the room node's last state needs a carer;
 * - occupied: a resident, all quiet (warm light).
 *
 * An apartment with no confirmed map yet is a flat outline of a typical
 * footprint [D], so the home still shows every apartment and says which are
 * not mapped.
 */
import type { ApartmentView, Layout, SiteView } from '@/data/contract';
import { EVENT_KIND_LABEL } from '@/dashboard/alarms/severity';
import { stateLabel, stateTone } from '@/dashboard/state/stateText';
import { apartmentStatusWords, stageWords } from '@/data/api/format';
import type { Vec2 } from '@/lib/vec';
import type { Tone } from '@/ui/status';

/**
 * How an apartment is drawn. `pending` is onboarding's: an apartment being
 * set up or mapped, drawn as a clearly visible neutral block (never the care
 * lens's `dark`, an unlit room at night, which nearly vanishes on the stage).
 */
export type WindowState = 'dark' | 'pending' | 'occupied' | 'attention' | 'alarm';

/** Room-node states whose tone (the one state vocabulary) asks a carer to look. */
const NEEDS_ATTENTION: ReadonlySet<Tone> = new Set<Tone>(['warning', 'serious', 'critical']);

export function windowState(a: ApartmentView): WindowState {
  if (!a.resident) return 'dark';
  if (a.openAlarm) return a.openAlarm.severity === 'Alarm' ? 'alarm' : 'attention';
  if (a.lastState && NEEDS_ATTENTION.has(stateTone(a.lastState.state))) return 'attention';
  return 'occupied';
}

/**
 * Onboarding's light: an apartment is lit once live, amber while its map is
 * reviewed or it is commissioned, a neutral block while it is set up or mapped.
 */
export function onboardingLight(a: ApartmentView): WindowState {
  if (a.status === 'Live') return 'occupied';
  if (a.status === 'Review' || a.status === 'Commissioning') return 'attention';
  return 'pending';
}

/** Onboarding's words for the hover card: the step, and where each device is. */
export function onboardingCaption(a: ApartmentView): string {
  const robot = a.devices.find((d) => d.kind === 'Robot');
  const node = a.devices.find((d) => d.kind === 'RoomNode');
  return [
    apartmentStatusWords(a.status),
    robot ? `robot ${robot.serial}${a.map ? ' on its dock' : ''}` : 'no robot claimed',
    node ? `room node ${node.serial}, placement not recorded` : 'no room node claimed',
  ].join(' · ');
}

/** What the apartment reports, in words, for its hover card. */
export function apartmentCaption(a: ApartmentView): string {
  if (!a.resident) return 'No resident';
  if (a.openAlarm) {
    return `${EVENT_KIND_LABEL[a.openAlarm.headlineKind]} · ${stageWords(a.openAlarm.stage)}`;
  }
  return a.lastState ? stateLabel(a.lastState.state) : 'No state reported yet';
}

/** The only map format drawn so far: an imported floor plan (`vigil-layout/1`). */
export const LAYOUT_FORMAT = 'vigil-layout/1';
/** [D] Footprint of an apartment that has no map yet, metres. */
export const UNMAPPED_SIZE_M: Vec2 = [4.2, 6];
/** [D] Space between apartments laid side by side, and between homes, metres. */
export const APARTMENT_GAP_M = 0.4;
export const SITE_GAP_M = 8;

export interface WallBox {
  /** Centre of the wall on the floor plan. */
  centre: Vec2;
  /** Direction along the wall, radians from +x. */
  angle: number;
  length: number;
  thickness: number;
  height: number;
}

export interface WindowPane {
  centre: Vec2;
  angle: number;
  width: number;
  /** Height of the pane's centre above the floor. */
  z: number;
  height: number;
}

export interface ApartmentModel {
  apartmentId: string;
  label: string;
  caption: string;
  state: WindowState;
  mapped: boolean;
  /** Room floors (plan metres, in the home's frame). */
  floors: Vec2[][];
  walls: WallBox[];
  windows: WindowPane[];
  centre: Vec2;
  /** The robot's dock from the map document (its mount), when the apartment has a claimed robot. */
  dock: Vec2 | null;
  /** Centre of every apartment-exit zone of the map, one per door out: where staff come in. */
  exits: Vec2[];
}

/** How a page lights and describes apartments: care state (default) or onboarding progress. */
export interface Lens {
  light: (a: ApartmentView) => WindowState;
  caption: (a: ApartmentView) => string;
}

export const CARE_LENS: Lens = { light: windowState, caption: apartmentCaption };
export const ONBOARDING_LENS: Lens = { light: onboardingLight, caption: onboardingCaption };

export interface HomeModel {
  siteId: string;
  name: string;
  apartments: ApartmentModel[];
  /** [minX, minY, maxX, maxY] on the plan. */
  bounds: [number, number, number, number];
}

type Bounds = [number, number, number, number];

function boundsOf(points: readonly Vec2[]): Bounds {
  let b: Bounds = [Infinity, Infinity, -Infinity, -Infinity];
  for (const [x, y] of points)
    b = [Math.min(b[0], x), Math.min(b[1], y), Math.max(b[2], x), Math.max(b[3], y)];
  return b;
}

function layoutPoints(l: Layout): Vec2[] {
  return [...l.rooms.flatMap((r) => r.polygon), ...l.walls.flatMap((w) => [w.a, w.b])];
}

function overlaps(a: Bounds, b: Bounds): boolean {
  const eps = 0.05;
  return a[0] < b[2] - eps && b[0] < a[2] - eps && a[1] < b[3] - eps && b[1] < a[3] - eps;
}

/** One apartment's plan moved by `shift`: walls, room floors, window panes and the robot's dock. */
function planOf(
  l: Layout,
  shift: Vec2,
): Pick<ApartmentModel, 'floors' | 'walls' | 'windows' | 'exits'> & { dockAt: Vec2 | null } {
  const mv = (p: Vec2): Vec2 => [p[0] + shift[0], p[1] + shift[1]];
  const walls = new Map(l.walls.map((w) => [w.id, w]));
  const dock = l.furniture.find((f) => f.kind === 'RobotDock');
  const exits = l.zones
    .filter((z) => z.kind === 'ApartmentExit' && z.polygon.length > 0)
    .map((z) => boundsOf(z.polygon))
    .map((b) => mv([(b[0] + b[2]) / 2, (b[1] + b[3]) / 2]));
  return {
    dockAt: dock ? mv(dock.position) : null,
    exits,
    floors: l.rooms.map((r) => r.polygon.map(mv)),
    walls: l.walls.map((w) => {
      const dx = w.b[0] - w.a[0];
      const dy = w.b[1] - w.a[1];
      return {
        centre: mv([(w.a[0] + w.b[0]) / 2, (w.a[1] + w.b[1]) / 2]),
        angle: Math.atan2(dy, dx),
        length: Math.hypot(dx, dy),
        thickness: w.thicknessM,
        height: w.heightM,
      };
    }),
    windows: l.openings.flatMap((o) => {
      const w = walls.get(o.wallId);
      if (o.kind !== 'Window' || !w) return [];
      const dx = w.b[0] - w.a[0];
      const dy = w.b[1] - w.a[1];
      const len = Math.hypot(dx, dy) || 1;
      const along = o.offsetM + o.widthM / 2;
      return [
        {
          centre: mv([w.a[0] + (dx / len) * along, w.a[1] + (dy / len) * along]),
          angle: Math.atan2(dy, dx),
          width: o.widthM,
          z: o.sillM + o.heightM / 2,
          height: o.heightM,
        },
      ];
    }),
  };
}

/**
 * The organisation's homes, side by side along x. Within a home the
 * apartments keep the positions their documents give them (the Demo's floor
 * plans share the home's frame); documents in their own frames (each robot
 * maps its apartment from its dock) would overlap, so then every apartment
 * is laid out in a row in the home's order instead.
 */
export function homeModels(
  sites: readonly SiteView[],
  documents: ReadonlyMap<string, Layout>,
  lens: Lens = CARE_LENS,
): HomeModel[] {
  const out: HomeModel[] = [];
  let cursor = 0;
  for (const s of sites) {
    const apartments = s.units.flatMap((u) => u.apartments);
    const mapped = apartments.flatMap((a) => {
      const l = documents.get(a.id);
      return l ? [{ a, l, b: boundsOf(layoutPoints(l)) }] : [];
    });
    const asGiven = mapped.every((m, i) => mapped.slice(i + 1).every((n) => !overlaps(m.b, n.b)));
    const given = asGiven && mapped.length > 0 ? mapped : [];
    const origin = given.length
      ? boundsOf(given.flatMap((m) => [[m.b[0], m.b[1]] as Vec2, [m.b[2], m.b[3]] as Vec2]))
      : null;
    // Shift the whole home so it starts at the cursor; rows continue after the given ones.
    const base: Vec2 = origin ? [cursor - origin[0], -origin[1]] : [cursor, 0];
    let row = origin ? cursor + (origin[2] - origin[0]) + APARTMENT_GAP_M : cursor;
    const models: ApartmentModel[] = apartments.map((a) => {
      const m = mapped.find((x) => x.a.id === a.id);
      const head = {
        apartmentId: a.id,
        label: a.label,
        caption: lens.caption(a),
        state: lens.light(a),
      };
      const hasRobot = a.devices.some((d) => d.kind === 'Robot');
      if (m) {
        const inPlace = given.includes(m);
        const shift: Vec2 = inPlace ? base : [row - m.b[0], -m.b[1]];
        if (!inPlace) row += m.b[2] - m.b[0] + APARTMENT_GAP_M;
        const { dockAt, ...plan } = planOf(m.l, shift);
        return {
          ...head,
          mapped: true,
          ...plan,
          centre: centreOf(plan.floors, m.b, shift),
          dock: hasRobot ? dockAt : null,
        };
      }
      const [w, d] = UNMAPPED_SIZE_M;
      const x0 = row;
      row += w + APARTMENT_GAP_M;
      const floor: Vec2[] = [
        [x0, 0],
        [x0 + w, 0],
        [x0 + w, d],
        [x0, d],
      ];
      return {
        ...head,
        mapped: false,
        floors: [floor],
        walls: [],
        windows: [],
        centre: [x0 + w / 2, d / 2],
        dock: null,
        exits: [],
      };
    });
    const all = models.flatMap((m) => m.floors.flat());
    const bounds = all.length ? boundsOf(all) : ([cursor, 0, cursor + 4, 4] as Bounds);
    out.push({ siteId: s.id, name: s.name, apartments: models, bounds });
    cursor = bounds[2] + SITE_GAP_M;
  }
  return out;
}

function centreOf(floors: readonly Vec2[][], b: Bounds, shift: Vec2): Vec2 {
  if (floors.length === 0) return [(b[0] + b[2]) / 2 + shift[0], (b[1] + b[3]) / 2 + shift[1]];
  const f = boundsOf(floors.flat());
  return [(f[0] + f[2]) / 2, (f[1] + f[3]) / 2];
}

/** Everything the homes cover, for the camera: centre on the plan and the larger side. */
export function extentOf(homes: readonly HomeModel[]): { centre: Vec2; span: number } {
  if (homes.length === 0) return { centre: [0, 0], span: 12 };
  const b = homes.reduce<Bounds>(
    (acc, h) => [
      Math.min(acc[0], h.bounds[0]),
      Math.min(acc[1], h.bounds[1]),
      Math.max(acc[2], h.bounds[2]),
      Math.max(acc[3], h.bounds[3]),
    ],
    [Infinity, Infinity, -Infinity, -Infinity],
  );
  return {
    centre: [(b[0] + b[2]) / 2, (b[1] + b[3]) / 2],
    span: Math.max(12, b[2] - b[0], b[3] - b[1]),
  };
}
