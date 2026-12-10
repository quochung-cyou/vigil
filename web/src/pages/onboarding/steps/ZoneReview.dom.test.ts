// @vitest-environment jsdom
/**
 * The map review in a browser document (ledger N-22): nothing is decided
 * when it opens, "This map is right" stays disabled until every zone is
 * kept or rejected, and it sends both lists; adding a zone and correcting a
 * zone's shape call the cloud's routes for them (vigil-cloud zones.rs).
 */
import { act, createElement } from 'react';
import { createRoot } from 'react-dom/client';
import { afterEach, describe, expect, it } from 'vitest';
import type { ApartmentView, MapVersionView, ZoneView } from '@/data/contract';
import { ZoneReview, type ReviewActions } from './ZoneReview';

// React's act() outside a test library.
(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const container = document.createElement('div');
document.body.append(container);
const root = createRoot(container);

afterEach(() => act(() => root.render(null)));

const square: [number, number][] = [
  [1, 0],
  [1.7, 0],
  [1.7, 0.5],
  [1, 0.5],
];

const zone = (id: string, kind: string, label: string): ZoneView => ({
  id,
  kind,
  label,
  polygon: square,
  confirmed: false,
});

const draft: MapVersionView = {
  id: 'map-1',
  apartmentId: 'apt-1',
  version: 1,
  status: 'Draft',
  source: 'FloorPlanImport',
  format: 'vigil-layout/1',
  sha256: '',
  bytes: 0,
  uploadedBy: 'Admin',
  createdAt: '2026-11-15T10:00:00Z',
  confirmedAt: null,
  zones: [
    zone('z-bed', 'BedExit', 'Bed exit'),
    zone('z-entrance', 'ApartmentExit', 'Apartment exit'),
    zone('z-false', 'ApartmentExit', 'Apartment exit'),
  ],
  sensors: [],
};

const apartment: ApartmentView = {
  id: 'apt-1',
  siteId: 's',
  unitId: 'u',
  label: 'Room 1',
  siteModelId: null,
  status: 'Review',
  resident: null,
  devices: [],
  map: null,
  draftMap: draft,
  lastState: null,
  robot: null,
  openAlarm: null,
  blockers: [],
};

interface Call {
  path: string;
  body: unknown;
  method: string;
}

/** A wizard whose every API call is recorded and answered. */
function wizard(clinical = true): { w: ReviewActions; calls: Call[] } {
  const calls: Call[] = [];
  const run = <T>(path: string, body: unknown, _explain?: unknown, method?: 'POST' | 'PATCH') => {
    calls.push({ path, body, method: method ?? 'POST' });
    return Promise.resolve({} as T);
  };
  return { w: { clinical, act: { run, busy: false, error: null, clear: () => {} } }, calls };
}

function render(w: ReviewActions) {
  act(() => root.render(createElement(ZoneReview, { w, a: apartment })));
}

const button = (text: string) => {
  const b = [...container.querySelectorAll('button')].find((x) => x.textContent?.includes(text));
  if (!b) throw new Error(`no button "${text}"`);
  return b;
};

const choice = (zoneId: string, value: 'keep' | 'reject') => {
  const r = container.querySelector<HTMLInputElement>(
    `li[data-zone="${zoneId}"] input[type="radio"][value="${value}"]`,
  );
  if (!r) throw new Error(`no ${value} choice for ${zoneId}`);
  return r;
};

/** Click, then let the action's call and the state after it settle. */
async function press(b: HTMLButtonElement) {
  await act(async () => {
    b.click();
    await new Promise((r) => setTimeout(r, 0));
  });
}

/** Type into a field as a person does (React reads the native input event). */
function type(el: HTMLInputElement | HTMLTextAreaElement | null, value: string) {
  if (!el) throw new Error('no field');
  const proto =
    el instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
  act(() => {
    Object.getOwnPropertyDescriptor(proto, 'value')?.set?.call(el, value);
    el.dispatchEvent(new Event('input', { bubbles: true }));
  });
}

describe('the map review in a document', () => {
  it('opens with nothing decided and confirms only once every zone is kept or rejected', async () => {
    const { w, calls } = wizard();
    render(w);
    const radios = [...container.querySelectorAll<HTMLInputElement>('input[type="radio"]')];
    expect(radios).toHaveLength(6);
    expect(radios.some((r) => r.checked)).toBe(false);
    const confirm = button('This map is right');
    expect(confirm.disabled).toBe(true);
    act(() => choice('z-bed', 'keep').click());
    act(() => choice('z-entrance', 'keep').click());
    expect(confirm.disabled).toBe(true);
    expect(container.querySelector('[data-undecided]')?.textContent).toBe(
      '1 of 3 zones still to keep or reject',
    );
    act(() => choice('z-false', 'reject').click());
    expect(confirm.disabled).toBe(false);
    await press(confirm);
    expect(calls).toEqual([
      {
        path: '/maps/map-1/confirm',
        body: { zoneIds: ['z-bed', 'z-entrance'], rejectedZoneIds: ['z-false'] },
        method: 'POST',
      },
    ]);
  });

  it('adds a zone the map missed through the cloud’s route', async () => {
    const { w, calls } = wizard();
    render(w);
    act(() => button('Add a zone the map missed').click());
    const form = container.querySelector('form[aria-label="Add a zone"]');
    expect(form?.querySelector('select')?.value).toBe('ApartmentExit');
    // No keep-out zone is offered: the robot does not honour one yet (ledger N-32).
    expect([...(form?.querySelectorAll('option') ?? [])].map((o) => o.value)).toEqual([
      'BedExit',
      'BathroomDoor',
      'ApartmentExit',
    ]);
    type(form?.querySelector('input') ?? null, 'Patio door');
    type(form?.querySelector('textarea') ?? null, '0, 1\n0.5, 1\n0.5, 2.6\n0, 2.6');
    await press(button('Add it'));
    expect(calls).toEqual([
      {
        path: '/maps/map-1/zones',
        body: {
          kind: 'ApartmentExit',
          label: 'Patio door',
          polygon: [
            [0, 1],
            [0.5, 1],
            [0.5, 2.6],
            [0, 2.6],
          ],
        },
        method: 'POST',
      },
    ]);
  });

  it('corrects a zone’s shape through the cloud’s route, and asks for its decision again', async () => {
    const { w, calls } = wizard();
    render(w);
    for (const [z, d] of [
      ['z-bed', 'keep'],
      ['z-entrance', 'keep'],
      ['z-false', 'reject'],
    ] as const) {
      act(() => choice(z, d).click());
    }
    expect(button('This map is right').disabled).toBe(false);
    const item = container.querySelector('li[data-zone="z-entrance"]');
    const edit = [...(item?.querySelectorAll('button') ?? [])].find((b) =>
      b.textContent?.includes('Correct its shape'),
    );
    act(() => edit?.click());
    const area = item?.querySelector('textarea') ?? null;
    expect(area?.value).toBe('1, 0\n1.7, 0\n1.7, 0.5\n1, 0.5');
    type(area, '1, 0\n1.9, 0\n1.9, 0.5\n1, 0.5');
    await press(button('Save the shape'));
    expect(calls).toEqual([
      {
        path: '/maps/map-1/zones/z-entrance',
        body: {
          polygon: [
            [1, 0],
            [1.9, 0],
            [1.9, 0.5],
            [1, 0.5],
          ],
        },
        method: 'PATCH',
      },
    ]);
    expect(choice('z-entrance', 'keep').checked).toBe(false);
    expect(button('This map is right').disabled).toBe(true);
  });

  it('refuses a mistyped shape before sending it', async () => {
    const { w, calls } = wizard();
    render(w);
    act(() => button('Add a zone the map missed').click());
    const form = container.querySelector('form[aria-label="Add a zone"]');
    type(form?.querySelector('input') ?? null, 'Patio door');
    type(form?.querySelector('textarea') ?? null, '0, 1\n0.5');
    await press(button('Add it'));
    expect(calls).toEqual([]);
    expect(container.textContent).toContain('Line 2 is not a point');
  });

  it('lets only a manager or nurse decide', () => {
    const { w } = wizard(false);
    render(w);
    const radios = [...container.querySelectorAll<HTMLInputElement>('input[type="radio"]')];
    expect(radios.every((r) => r.disabled)).toBe(true);
    expect([...container.querySelectorAll('button')].map((b) => b.textContent)).toEqual([]);
    expect(container.textContent).toContain('A manager or nurse confirms the map.');
  });
});
