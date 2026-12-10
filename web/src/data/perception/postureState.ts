/**
 * The person state a perceived posture amounts to. The camera classifies
 * eight postures; walking splits on whether the walking aid was found at the
 * person's side (the care engine treats walking without it as a risk).
 */
import type { PerceivedPerson, PersonState } from '@/data/contract';

export function postureState(p: Pick<PerceivedPerson, 'posture' | 'withAid'>): PersonState {
  if (p.posture === 'Walking') return p.withAid ? 'WalkingWithAid' : 'Walking';
  return p.posture;
}
