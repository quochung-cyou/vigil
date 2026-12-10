// @vitest-environment jsdom
/**
 * Step 5 in a browser document: a resident who uses a walking aid is asked
 * for no walker hitch any more. Robot walker delivery was descoped on
 * 2026-11-15 and the hitch item is retired in the cloud's catalogue
 * (vigil-cloud commissioning.rs), so the step neither offers nor shows it,
 * even beside a hitch item stored before the retirement.
 */
import { act, createElement } from 'react';
import { createRoot } from 'react-dom/client';
import { afterEach, describe, expect, it } from 'vitest';
import type { ApartmentView, CommissioningView, SiteView } from '@/data/contract';
import type { Wizard } from '../useWizard';
import { ResidentsStep } from './ResidentsStep';

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const container = document.createElement('div');
document.body.append(container);
const root = createRoot(container);

afterEach(() => act(() => root.render(null)));

const apartment = {
  id: 'apt-1',
  label: 'Room 1',
  resident: {
    id: 'r1',
    pseudonym: 'R-1',
    label: 'Ann',
    apartmentId: 'apt-1',
    usesWalkingAid: true,
    fallRisk: 'High',
    admittedAt: '2026-11-12T10:00:00Z',
  },
} as ApartmentView;

const commissioning: CommissioningView = {
  siteId: 'site-1',
  catalogue: [],
  // A hitch recorded before the retirement, as the earlier code stored it.
  items: [
    {
      id: 'i1',
      category: 'WalkerHitch',
      scopeId: 'r1',
      status: 'Collected',
      source: 'Admin',
      valueSha256: '',
      value: '{"fittedBy":"Installer","robotSeated":false}',
      collectedAt: '2026-11-13T10:00:00Z',
      signedOffBy: null,
      signedOffAt: null,
    },
  ],
  blockers: [],
  exits: [],
  stepDowns: [],
};

const w = {
  site: { id: 'site-1' } as SiteView,
  apartments: [apartment],
  commissioning,
  clinical: true,
  act: { run: () => Promise.resolve(null), busy: false, error: null, clear: () => {} },
} as unknown as Wizard;

describe('the residents step in a document', () => {
  it('asks for no walker hitch for a resident who uses a walking aid', () => {
    act(() => root.render(createElement(ResidentsStep, { w, next: () => {}, go: () => {} })));
    expect(container.textContent).toContain('uses a walking aid');
    expect(container.textContent?.toLowerCase()).not.toContain('hitch');
    expect(container.querySelectorAll('form')).toHaveLength(0);
  });
});
