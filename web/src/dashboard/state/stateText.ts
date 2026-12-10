/**
 * How each person state reads to care staff: a short label, a sentence, and
 * a status tone. Tones are deliberately conservative at night: anything that
 * precedes a fall (sitting on the bed edge, standing, walking without the aid)
 * is a warning or worse; a person on the floor is critical.
 */
import type { PersonState } from '@/data/contract';
import type { Tone } from '@/ui/status';

export interface StateText {
  label: string;
  sentence: string;
  tone: Tone;
}

export const STATE_TEXT: Record<PersonState, StateText> = {
  LyingInBed: { label: 'In bed', sentence: 'Lying in bed', tone: 'good' },
  SittingInBed: { label: 'Sitting up in bed', sentence: 'Sitting up in bed', tone: 'good' },
  SittingOnBedEdge: {
    label: 'On bed edge',
    sentence: 'Sitting on the edge of the bed',
    tone: 'warning',
  },
  SittingInChair: { label: 'In chair', sentence: 'Sitting in a chair', tone: 'good' },
  SittingInWheelchair: {
    label: 'In wheelchair',
    sentence: 'Sitting in the wheelchair',
    tone: 'good',
  },
  Standing: { label: 'Standing', sentence: 'Standing up', tone: 'warning' },
  WalkingWithAid: {
    label: 'Walking with aid',
    sentence: 'Walking with the walking aid',
    tone: 'warning',
  },
  Walking: {
    label: 'Walking, no aid',
    sentence: 'Walking without the walking aid',
    tone: 'serious',
  },
  Kneeling: { label: 'Kneeling', sentence: 'Kneeling on the floor', tone: 'serious' },
  SittingOnFloor: { label: 'On the floor', sentence: 'Sitting on the floor', tone: 'critical' },
  LyingOnFloor: { label: 'On the floor', sentence: 'Lying on the floor', tone: 'critical' },
  OutOfView: { label: 'Out of view', sentence: 'Not visible to the sensors', tone: 'neutral' },
  InBathroom: { label: 'In bathroom', sentence: 'In the bathroom (not filmed)', tone: 'neutral' },
  InCommonArea: { label: 'In common area', sentence: 'In the common area', tone: 'neutral' },
};

export function stateLabel(state: PersonState): string {
  return STATE_TEXT[state].label;
}

export function stateTone(state: PersonState): Tone {
  return STATE_TEXT[state].tone;
}

/** The label staff read: "Asleep" for a resident lying in bed asleep, otherwise the state. */
export function displayStateLabel(state: PersonState, asleep = false): string {
  return asleep && state === 'LyingInBed' ? 'Asleep' : stateLabel(state);
}
