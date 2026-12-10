/**
 * The apartment map shown beside the mapping and review steps: the one in
 * view (`?apt=`, else the first with a map) and its robot's map document,
 * read through the API (`GET .../maps/{map}/document`), in 3D. An imported
 * floor plan is not a robot map and is not drawn here.
 */
import { useEffect, useState } from 'react';
import { useSearchParams } from 'react-router';
import type { ApartmentView, MapVersionView, RegisteredSensor, SiteMap } from '@/data/contract';
import { useResource } from '@/data/api/useResource';
import { fixedSensorWords } from '@/data/hardware/assembly';
import { loadMappingRun, type MappingRun } from '../mapping/mappingRun';
import type { Wizard } from '../useWizard';

export const SITE_MAP_FORMAT = 'vigil-sitemap/1';

/**
 * Where a map version came from, in words: what the document is (a robot's
 * map or a floor plan, by its format) and who sent it (the robot through its
 * gateway, or an admin's import, by its source).
 */
export function mapProvenance(v: Pick<MapVersionView, 'source' | 'format' | 'uploadedBy'>): string {
  if (v.source === 'RobotMapping') return `Mapped by its robot (${v.uploadedBy})`;
  return v.format === SITE_MAP_FORMAT
    ? `A robot’s map, imported by ${v.uploadedBy}`
    : `From a floor plan imported by ${v.uploadedBy}`;
}

/**
 * What the sensor coverage on the map shows, in words: each sensor fixed in
 * a room that is drawn (named, with how it was placed and its error), then
 * how to read the tints. Empty when none is registered.
 */
export function coverageWords(sensors: readonly RegisteredSensor[]): string {
  const drawn = sensors.flatMap((s) => {
    const name = fixedSensorWords(s.kind);
    return name
      ? [`the ${name} ${s.deviceId}, placed by ${s.method} ± ${s.residual} ${s.residualUnit}`]
      : [];
  });
  if (drawn.length === 0) return '';
  return `Coverage of ${drawn.join('; ')}: tinted where it sees the floor or furniture, grey where a wall or furniture hides it.`;
}

/** The apartment whose map is in view, and a way to choose another. */
export function useMapInView(w: Wizard): {
  apartment: ApartmentView | null;
  choose: (id: string) => void;
} {
  const [params, setParams] = useSearchParams();
  const asked = params.get('apt');
  const withMap = w.apartments.filter((a) => a.draftMap ?? a.map);
  const apartment =
    w.apartments.find((a) => a.id === asked) ?? withMap[0] ?? w.apartments[0] ?? null;
  const choose = (id: string) => {
    const p = new URLSearchParams(params);
    p.set('apt', id);
    setParams(p, { replace: true });
  };
  return { apartment, choose };
}

/** The robot's map of an apartment (the draft under review, else the confirmed one). */
export function useRobotMap(w: Wizard, a: ApartmentView | null) {
  const version = a ? (a.draftMap ?? a.map) : null;
  const robot = version?.format === SITE_MAP_FORMAT ? version : null;
  // A map version's document never changes (a new map is a new version, with its own id),
  // so it is read once, not again on every change-feed message (device heartbeats).
  const doc = useResource<SiteMap>(
    w.org.source,
    robot ? `${w.base}/maps/${robot.id}/document` : null,
  );
  return { version, map: robot ? doc.data : null, error: doc.error };
}

export type RunState =
  | { status: 'loading' }
  | { status: 'none' }
  | { status: 'ready'; run: MappingRun }
  | { status: 'error'; error: string };

/**
 * The robot's run of a map version: loading, not sent yet, ready, or refused
 * (bad sha256, bad file). A run, once read, never changes (it is checked
 * against its sha256), so it is kept: playback does not restart when the
 * organisation's data changes. Until it has arrived, it is looked for again
 * on every change-feed update.
 */
export function useMappingRun(
  w: Wizard,
  version: MapVersionView | null,
  map: SiteMap | null,
): RunState {
  const id = version && map ? version.id : null;
  const [state, setState] = useState<{ id: string; run: RunState } | null>(null);
  const settled = state?.id === id && state.run.status === 'ready';
  const attempt = settled ? -1 : w.org.version;
  const source = w.org.source;
  const base = w.base;
  useEffect(() => {
    if (!id || !map || settled) return;
    let alive = true;
    loadMappingRun(source, base, id, map).then(
      (run) => alive && setState({ id, run: run ? { status: 'ready', run } : { status: 'none' } }),
      (e: unknown) =>
        alive &&
        setState({
          id,
          run: { status: 'error', error: e instanceof Error ? e.message : String(e) },
        }),
    );
    return () => {
      alive = false;
    };
  }, [id, attempt, settled, map, source, base]);
  if (!id) return { status: 'none' };
  return state?.id === id ? state.run : { status: 'loading' };
}
