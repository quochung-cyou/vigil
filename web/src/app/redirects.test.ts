import { describe, expect, it } from 'vitest';
import type { WingRecording } from '@/data/contract';
import { parseWing } from '@/data/home/parseWing';
import { jsonAsset } from '@/test/fixtures';
import wingNightUrl from '../../public/recordings/wing_night.json.gz?inline';
import { apartmentNamed, APARTMENT_PARAM, careHomeParams, sitePath } from './paths';

const wing: WingRecording = parseWing(await jsonAsset(wingNightUrl));

/** Where `/wing?…` and `/ward?…` send their visitor (DemoSiteRedirect), for the Demo's site. */
function target(search: string, w: WingRecording | null = wing): string {
  return sitePath('demo', 'site-1', careHomeParams(new URLSearchParams(search), w));
}

describe('the retired Wing and Ward links open the care home', () => {
  it('as the Demo site page, at the same moment and view', () => {
    expect(target('')).toBe('/t/demo/s/site-1');
    expect(target('t=149.0&paused=1&speed=4&body=points')).toBe(
      '/t/demo/s/site-1?t=149.0&paused=1&speed=4&body=points',
    );
  });

  it("zoomed into the old Ward link's room: the apartment its resident lives in", () => {
    const apt = wing.apartments.find((a) => a.residentId === 'resident-3');
    expect(apt).toBeDefined();
    const q = new URLSearchParams(target('room=resident-3&t=10').split('?')[1]);
    expect(q.get(APARTMENT_PARAM)).toBe(apt?.id);
    expect(q.has('room')).toBe(false);
    expect(q.get('t')).toBe('10');
    // The care home reads it back as that apartment.
    expect(apartmentNamed(wing, q.get(APARTMENT_PARAM))).toBe(apt?.id);
  });

  it("without the Ward's own parameters: the day summary retired with it", () => {
    expect(target('period=day&t=5')).toBe('/t/demo/s/site-1?t=5');
    // A room no apartment has, or no wing to look it up in, names no apartment.
    expect(target('room=nobody')).toBe('/t/demo/s/site-1');
    expect(target('room=resident-3', null)).toBe('/t/demo/s/site-1');
  });

  it('keeps an apartment the link already names', () => {
    expect(target('apt=2&room=resident-3')).toBe('/t/demo/s/site-1?apt=2');
  });

  it('encodes the organisation and site ids', () => {
    expect(sitePath('a b', 's/1')).toBe('/t/a%20b/s/s%2F1');
  });
});
