/**
 * Links into the site's views, one place per link format (docs/SITE_MAP.md).
 * A leaf module: scenes and panels import it without importing the router.
 */
import type { WingRecording } from '@/data/contract';

/** The two lenses of the resident view: care staff (everything) or a family member (privacy-reduced). */
export const RESIDENT_LENSES = ['staff', 'family'] as const;
export type ResidentLens = (typeof RESIDENT_LENSES)[number];

/** `?lens=` of a resident link: staff when absent or unknown. */
export function lensFrom(param: string | null | undefined): ResidentLens {
  return param === 'family' ? 'family' : 'staff';
}

export interface ResidentPathOptions {
  /** Playback time of the home run to open at (seconds). */
  t?: number;
  /** The family lens; the staff lens is the default and is not written. */
  lens?: ResidentLens;
  /** Other deep-link parameters to carry over (view, paused, speed, hide, still, quality, ...). */
  keep?: URLSearchParams;
}

/** `/resident/<id>?t=<t>&lens=family`: one resident's apartment on the home's clock. */
export function residentPath(residentId: string, options: ResidentPathOptions = {}): string {
  const q = new URLSearchParams(options.keep);
  if (options.t !== undefined && Number.isFinite(options.t)) q.set('t', options.t.toFixed(1));
  if (options.lens === 'family') q.set('lens', 'family');
  const query = q.toString();
  return `/resident/${encodeURIComponent(residentId)}${query ? `?${query}` : ''}`;
}

/** The care home: where every apartment and resident view is opened from. */
export const CARE_HOME_PATH = '/wing';

/** `?apt=` of a care-home link: the apartment the building opens on, by id ("apt-3") or number ("3"). */
export const APARTMENT_PARAM = 'apt';

/** `/t/<tenant>/s/<site>?…`: one care home, with the deep-link parameters given (t, paused, apt, ...). */
export function sitePath(tenant: string, siteId: string, keep?: URLSearchParams): string {
  const query = new URLSearchParams(keep).toString();
  const path = `/t/${encodeURIComponent(tenant)}/s/${encodeURIComponent(siteId)}`;
  return `${path}${query ? `?${query}` : ''}`;
}

/**
 * An old `/wing` or `/ward` link's parameters on the care home: every one
 * carries on (t, paused, speed, body, ...) but the Ward's own. Its `room=`
 * (a resident, whose room it opened zoomed into) becomes `apt=`, the
 * apartment that resident lives in, once the wing is known; its `period=`
 * (the night or the 24-hour day summary) is dropped, as the day summary
 * retired with the Ward.
 */
export function careHomeParams(
  params: URLSearchParams,
  wing: WingRecording | null,
): URLSearchParams {
  const q = new URLSearchParams(params);
  const room = q.get('room');
  q.delete('room');
  q.delete('period');
  const apartment = room === null ? undefined : wing?.apartments.find((a) => a.residentId === room);
  if (apartment && !q.has(APARTMENT_PARAM)) q.set(APARTMENT_PARAM, apartment.id);
  return q;
}

/**
 * The apartment an old Twin link names (`?apt=`), by id ("apt-3") or number
 * ("3"); the first apartment when the link names none.
 */
export function apartmentNamed(wing: WingRecording, apt: string | null): string | undefined {
  if (apt === null) return wing.apartments[0]?.id;
  return wing.apartments.find((a) => a.id === apt || String(a.number) === apt)?.id;
}
