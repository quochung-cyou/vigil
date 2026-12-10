// @vitest-environment jsdom
/**
 * The rooms the robot drives, checked for step-downs, in a browser document
 * (ledger N-31): every room reads NOT CHECKED until the cloud says the check
 * is signed off, nothing is ticked at first, the check is sent only once
 * every room and the thresholds are ticked, and it goes to the cloud as the
 * "No step-downs in robot zones confirmed" item (vigil-cloud stepdowns.rs).
 */
import { act, createElement } from 'react';
import { createRoot } from 'react-dom/client';
import { afterEach, describe, expect, it } from 'vitest';
import type {
  ApartmentStepDowns,
  ApartmentView,
  SiteView,
  StepDownsConfirmedValue,
} from '@/data/contract';
import type { Wizard } from '../useWizard';
import { StepDownsCheck } from './StepDownsCheck';

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const container = document.createElement('div');
document.body.append(container);
const root = createRoot(container);

afterEach(() => act(() => root.render(null)));

const sd: ApartmentStepDowns = {
  apartmentId: 'apt-1',
  mapId: 'map-1',
  version: 1,
  status: 'Missing',
  rooms: [
    { roomId: 'r-bed', label: 'Bedroom', watch: 'Unwatched' },
    { roomId: 'r-bath', label: 'Bathroom', watch: 'Unwatched' },
  ],
  thresholdsRemoved: false,
};

const apartment = { id: 'apt-1', label: 'Room 1' } as ApartmentView;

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
    w: {
      clinical: true,
      site: { id: 'site-1' } as SiteView,
      act: { run, busy: false, error: null, clear: () => {} },
    },
    calls,
  };
}

function tick(sel: string) {
  const box = container.querySelector<HTMLInputElement>(sel);
  if (!box) throw new Error(`no ${sel}`);
  act(() => box.click());
}

describe('the step-downs check in a document', () => {
  it('shows every room NOT CHECKED until signed off', () => {
    const { w } = wizard();
    act(() => root.render(createElement(StepDownsCheck, { w, a: apartment, sd })));
    for (const r of ['r-bed', 'r-bath']) {
      expect(container.querySelector(`li[data-room="${r}"]`)?.textContent).toContain('NOT CHECKED');
    }
    act(() => root.render(null));
    const signed: ApartmentStepDowns = {
      ...sd,
      status: 'SignedOff',
      thresholdsRemoved: true,
      rooms: sd.rooms.map((r) => ({ ...r, watch: 'Confirmed' as const })),
    };
    act(() => root.render(createElement(StepDownsCheck, { w, a: apartment, sd: signed })));
    expect(container.textContent).not.toContain('NOT CHECKED');
    expect(container.textContent).toContain('Checked and signed off.');
  });

  it('sends the check only once every room and the thresholds are ticked', async () => {
    const { w, calls } = wizard();
    act(() => root.render(createElement(StepDownsCheck, { w, a: apartment, sd })));
    const boxes = [...container.querySelectorAll<HTMLInputElement>('input[type="checkbox"]')];
    expect(boxes.some((b) => b.checked)).toBe(false);
    expect(container.textContent).toContain(
      'The robot cannot go live in an apartment with a step-down in a room it drives.',
    );
    expect(container.textContent).not.toMatch(/ledger|\bN-\d{2}\b/);
    const submit = [...container.querySelectorAll('button')].find((b) =>
      b.textContent?.includes('No step-downs in robot zones confirmed'),
    );
    expect(submit?.disabled).toBe(true);
    tick('input[data-room-tick="r-bed"]');
    tick('input[data-thresholds]');
    const who = [...container.querySelectorAll('label')].find((l) =>
      l.textContent?.startsWith('Who checked'),
    );
    const input = who?.querySelector('input');
    act(() => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')?.set?.call(
        input,
        'A. Berg',
      );
      input?.dispatchEvent(new Event('input', { bubbles: true }));
    });
    expect(submit?.disabled).toBe(true);
    expect(container.textContent).toContain('Bathroom');
    tick('input[data-room-tick="r-bath"]');
    expect(submit?.disabled).toBe(false);
    await act(async () => {
      submit?.click();
      await new Promise((r) => setTimeout(r, 0));
    });
    expect(calls.map((c) => [c.path, c.body.category, c.body.scopeId])).toEqual([
      ['/sites/site-1/commissioning', 'StepDownsConfirmed', 'apt-1'],
    ]);
    const v = JSON.parse(calls[0]?.body.value ?? '{}') as StepDownsConfirmedValue;
    expect(v).toEqual({
      mapId: 'map-1',
      version: 1,
      rooms: [
        { roomId: 'r-bed', noStepDown: true },
        { roomId: 'r-bath', noStepDown: true },
      ],
      thresholdsRemoved: true,
      checkedBy: 'A. Berg',
    });
  });
});
