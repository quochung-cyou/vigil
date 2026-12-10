// @vitest-environment jsdom
/**
 * The ways out on the commissioning record, in a browser document: every
 * door and the unlisted windows read UNWATCHED until the cloud says the
 * check is signed off, and the installer's check is sent as the "Exits
 * confirmed" item (vigil-cloud exits.rs), with nothing chosen for them.
 */
import { act, createElement } from 'react';
import { createRoot } from 'react-dom/client';
import { afterEach, describe, expect, it } from 'vitest';
import type { ApartmentExits, ApartmentView, ExitsConfirmedValue, SiteView } from '@/data/contract';
import type { Wizard } from '../useWizard';
import { ExitsCheck } from './ExitsCheck';

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const container = document.createElement('div');
document.body.append(container);
const root = createRoot(container);

afterEach(() => act(() => root.render(null)));

const polygon: [number, number][] = [
  [1, 0],
  [1.9, 0],
  [1.9, 0.5],
];

const ex: ApartmentExits = {
  apartmentId: 'apt-1',
  mapId: 'map-1',
  version: 1,
  status: 'Missing',
  zones: [
    {
      zoneId: 'z1',
      label: 'Apartment exit',
      polygon,
      origin: 'Edited',
      window: null,
      watch: 'Unwatched',
    },
    {
      zoneId: 'z2',
      label: 'Patio door',
      polygon,
      origin: 'Added',
      window: null,
      watch: 'Unwatched',
    },
    {
      zoneId: 'z3',
      label: 'Garden window',
      polygon,
      origin: 'Added',
      window: null,
      watch: 'Unwatched',
    },
  ],
  windows: [],
  windowsKnown: false,
};

const apartment = { id: 'apt-1', label: 'Room 1' } as ApartmentView;
const home = { id: 'site-1' } as SiteView;

interface Call {
  path: string;
  body: { category: string; scopeId: string; value: string };
}

function wizard(): { w: Pick<Wizard, 'act' | 'clinical' | 'site'>; calls: Call[] } {
  const calls: Call[] = [];
  const run = <T>(path: string, body: unknown) => {
    calls.push({ path, body: body as Call['body'] });
    return Promise.resolve({} as T);
  };
  return {
    w: { clinical: true, site: home, act: { run, busy: false, error: null, clear: () => {} } },
    calls,
  };
}

function set(el: HTMLInputElement | HTMLSelectElement | null | undefined, value: string) {
  if (!el) throw new Error('no field');
  const proto =
    el instanceof HTMLSelectElement ? HTMLSelectElement.prototype : HTMLInputElement.prototype;
  act(() => {
    Object.getOwnPropertyDescriptor(proto, 'value')?.set?.call(el, value);
    el.dispatchEvent(
      new Event(el instanceof HTMLSelectElement ? 'change' : 'input', { bubbles: true }),
    );
  });
}

const button = (text: string) => {
  const b = [...container.querySelectorAll('button')].find((x) => x.textContent?.includes(text));
  if (!b) throw new Error(`no button "${text}"`);
  return b;
};

describe('the ways out on the commissioning record', () => {
  it('shows every door and the unlisted windows UNWATCHED until signed off', () => {
    const { w } = wizard();
    act(() => root.render(createElement(ExitsCheck, { w, a: apartment, ex })));
    const unwatched = (sel: string) =>
      container.querySelector(sel)?.textContent?.includes('UNWATCHED');
    expect(['z1', 'z2', 'z3'].every((z) => unwatched(`li[data-door="${z}"]`))).toBe(true);
    expect(unwatched('li[data-window="unknown"]')).toBe(true);
    const signed: ApartmentExits = {
      ...ex,
      status: 'SignedOff',
      windowsKnown: true,
      zones: ex.zones.map((z) => ({
        ...z,
        watch: 'Confirmed' as const,
        window: z.zoneId === 'z3' ? 'Garden window' : null,
      })),
      windows: [
        {
          name: 'Garden window',
          secureMeasure: 'NoSecureMeasure',
          exitZoneId: 'z3',
          watch: 'Confirmed',
        },
      ],
    };
    act(() => root.render(null));
    act(() => root.render(createElement(ExitsCheck, { w, a: apartment, ex: signed })));
    expect(container.textContent).not.toContain('UNWATCHED');
    expect(container.querySelector('li[data-door="z3"]')).toBeNull();
    expect(container.querySelector('li[data-window="Garden window"]')?.textContent).toContain(
      'Garden window',
    );
  });

  it('sends the check on site as the Exits confirmed item, once every window is answered', async () => {
    const { w, calls } = wizard();
    act(() => root.render(createElement(ExitsCheck, { w, a: apartment, ex })));
    const submit = button('Every door and window is checked');
    expect(submit.disabled).toBe(true);
    act(() => button('Add a window').click());
    const row = container.querySelector('[data-window-row="0"]');
    set(row?.querySelector('input'), 'Garden window');
    const measure = row?.querySelector('select');
    expect(measure?.value).toBe('');
    set(measure, 'NoSecureMeasure');
    expect(submit.disabled).toBe(true);
    set(container.querySelector('[data-window-row="0"]')?.querySelectorAll('select')[1], 'z3');
    const who = [...container.querySelectorAll('label')].find((l) =>
      l.textContent?.startsWith('Who checked'),
    );
    set(who?.querySelector('input'), 'A. Berg');
    expect(submit.disabled).toBe(false);
    await act(async () => {
      submit.click();
      await new Promise((r) => setTimeout(r, 0));
    });
    expect(calls.map((c) => [c.path, c.body.category, c.body.scopeId])).toEqual([
      ['/sites/site-1/commissioning', 'ExitsConfirmed', 'apt-1'],
    ]);
    const v = JSON.parse(calls[0]?.body.value ?? '{}') as ExitsConfirmedValue;
    expect(v.doors.map((d) => d.zoneId)).toEqual(['z1', 'z2']);
    expect(v.windows).toEqual([
      { name: 'Garden window', secureMeasure: 'NoSecureMeasure', exitZoneId: 'z3' },
    ]);
    expect([v.mapId, v.version, v.confirmedBy, v.noGroundFloorBedroomWindows]).toEqual([
      'map-1',
      1,
      'A. Berg',
      false,
    ]);
  });
});
