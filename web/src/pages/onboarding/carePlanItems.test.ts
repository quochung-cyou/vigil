import { describe, expect, it } from 'vitest';
import type { CommissioningItemView, CommissioningView, ResidentView } from '@/data/contract';
import { carePlanSummary } from './carePlanItems';
import type { Wizard } from './useWizard';

const resident = { id: 'r1', label: 'Ann' } as ResidentView;

function item(category: CommissioningItemView['category'], value: object): CommissioningItemView {
  return {
    id: category,
    category,
    scopeId: 'r1',
    status: 'SignedOff',
    source: 'account:nurse',
    valueSha256: '',
    value: JSON.stringify(value),
    collectedAt: '',
    signedOffBy: 'Nurse Mai',
    signedOffAt: '',
  };
}

function wizard(items: CommissioningItemView[]): Wizard {
  const commissioning: CommissioningView = {
    siteId: 's',
    catalogue: [],
    items,
    blockers: [],
    exits: [],
    stepDowns: [],
  };
  return { commissioning } as Wizard;
}

describe('a resident’s care plan in a line', () => {
  it('is absent until entered', () => {
    expect(carePlanSummary(wizard([]), resident)).toBeNull();
  });

  it('reads the saved plan back, and never claims the room sensor applies it yet', () => {
    const w = wizard([
      item('AlarmThresholds', {
        nightStart: '21:30',
        nightEnd: '07:00',
        debounceS: null,
        aidReachM: null,
        longBathroomMin: 20,
        carePlanRef: 'Care plan 12 Nov',
        wanderRisk: true,
        apartmentDoorAlert: true,
        exitDwellS: null,
      }),
      item('Consent', {
        careMonitoring: true,
        emergencyVideo: false,
        productImprovement: false,
        givenBy: 'Ann',
        documentRef: 'CF-1',
      }),
    ]);
    expect(carePlanSummary(w, resident)).toBe(
      'night 21:30–07:00 · bathroom after 20 min · leaving at night is urgent · no camera · saved, not yet applied on the room sensor',
    );
  });

  it('says when their getting out of bed at night calls staff', () => {
    const plan = {
      nightStart: '22:00',
      nightEnd: '06:30',
      debounceS: null,
      aidReachM: null,
      longBathroomMin: 15,
      carePlanRef: 'Falls assessment 3 Nov',
      wanderRisk: false,
      bedExitCallAtNight: true,
      apartmentDoorAlert: false,
      exitDwellS: null,
    };
    expect(carePlanSummary(wizard([item('AlarmThresholds', plan)]), resident)).toBe(
      'night 22:00–06:30 · bathroom after 15 min · staff called when out of bed at night · saved, not yet applied on the room sensor',
    );
    const off = { ...plan, bedExitCallAtNight: false };
    expect(carePlanSummary(wizard([item('AlarmThresholds', off)]), resident)).not.toContain(
      'out of bed',
    );
  });
});
