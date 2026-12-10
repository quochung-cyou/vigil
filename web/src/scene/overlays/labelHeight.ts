import type { PersonFrame } from '@/data/contract';

/** Height (m) to float a person's label at, just above their head for the posture. */
export function labelHeight(person: Pick<PersonFrame, 'posture' | 'supportHeightM'>): number {
  switch (person.posture) {
    case 'Standing':
    case 'Walking':
      return 1.95;
    case 'Sitting':
      return person.supportHeightM + 1.05;
    case 'Lying':
      return person.supportHeightM + 0.55;
    case 'OnFloor':
      return 0.75;
  }
}
