/**
 * A resident's care-plan items as the cloud keeps them (commissioning.rs):
 * the current item of a category, its value (JSON text, readable since
 * platform-3), whether a nurse signed it, and the plan in one line.
 */
import type {
  AlarmThresholdsValue,
  CommissioningItemView,
  ConsentValue,
  DataCategory,
  ResidentView,
} from '@/data/contract';
import type { Wizard } from './useWizard';

export function itemOf(w: Wizard, c: DataCategory, scope: string): CommissioningItemView | null {
  return w.commissioning?.items.find((i) => i.category === c && i.scopeId === scope) ?? null;
}

export function valueOf<T>(item: CommissioningItemView | null): T | null {
  if (!item) return null;
  try {
    return JSON.parse(item.value) as T;
  } catch {
    return null;
  }
}

export function signedWords(item: CommissioningItemView | null): string {
  if (!item) return 'not entered';
  return item.signedOffBy ? `signed by ${item.signedOffBy}` : 'waiting for a nurse to sign';
}

/**
 * Where a saved care plan stands on the room sensor. The cloud keeps it,
 * but delivering it to the room node (a signed plan the node acknowledges,
 * PLATFORM and DEVICES' E3) is not in place yet, and nothing reports that a
 * node applied one, so every saved plan is "saved, not yet applied"; the
 * sensor keeps the product's standard settings until then.
 */
export const CARE_PLAN_DELIVERY =
  'Saved. The room sensor will use it once it has been delivered to it; until then it keeps its standard settings.';

/** The care plan in one line, for the resident's card. */
export function carePlanSummary(w: Wizard, r: ResidentView): string | null {
  const plan = valueOf<AlarmThresholdsValue>(itemOf(w, 'AlarmThresholds', r.id));
  const consent = valueOf<ConsentValue>(itemOf(w, 'Consent', r.id));
  if (!plan && !consent) return null;
  const parts: string[] = [];
  if (plan) {
    parts.push(`night ${plan.nightStart}–${plan.nightEnd}`);
    parts.push(`bathroom after ${plan.longBathroomMin} min`);
    if (plan.apartmentDoorAlert)
      parts.push(plan.wanderRisk ? 'leaving at night is urgent' : 'door alert at night');
    if (plan.bedExitCallAtNight) parts.push('staff called when out of bed at night');
  }
  if (consent) parts.push(consent.emergencyVideo ? 'camera in emergencies' : 'no camera');
  if (plan) parts.push('saved, not yet applied on the room sensor');
  return parts.join(' · ');
}
