import { describe, expect, it } from 'vitest';
import type { MappedFurniture, ReplayObject } from '@/data/contract';
import { needsConfirmation, objectCaption, objectTitle } from './objectWords';

function mapped(over: Partial<MappedFurniture> = {}): MappedFurniture {
  return {
    item: {
      id: 'item-1',
      kind: 'Bed',
      position: [1, 2],
      yawRad: 0,
      sizeM: [2.05, 0.95, 0.55],
      movable: false,
    },
    roomId: 'room-1',
    kindScore: 0.92,
    alternative: null,
    heightMeasured: true,
    ...over,
  };
}

const replay = (needs: boolean): ReplayObject => ({
  id: 'item-1',
  firstSeenS: 40,
  classifiedS: 490,
  confidence: 0.4,
  needsConfirmation: needs,
  frontMeasured: false,
});

describe('the robot’s objects in words', () => {
  it('asks the manager when the fit is low or a runner-up is close, unless the run says otherwise', () => {
    expect(needsConfirmation(mapped(), null)).toBe(false);
    expect(needsConfirmation(mapped({ kindScore: 0.33 }), null)).toBe(true);
    expect(needsConfirmation(mapped({ alternative: 'Sofa' }), null)).toBe(true);
    expect(needsConfirmation(mapped({ kindScore: 0.33 }), replay(false))).toBe(false);
    expect(needsConfirmation(mapped(), replay(true))).toBe(true);
  });

  it('names an unsure object with its runner-up', () => {
    const f = mapped({ alternative: 'Sofa' });
    expect(objectTitle('Bed', f, false)).toBe('Bed');
    expect(objectTitle('Bed', f, true)).toBe('Bed or sofa?');
    expect(objectTitle('Wardrobe', mapped(), true)).toBe('Wardrobe?');
  });

  it('says how it was measured, and when the height shown is a typical one', () => {
    expect(objectCaption(mapped())).toBe('2.05 × 0.95 m, 0.55 m tall · fits a bed 92 %');
    expect(objectCaption(mapped({ alternative: 'Sofa' }))).toBe(
      '2.05 × 0.95 m, 0.55 m tall · fits a bed 92 %, close to a sofa too',
    );
    expect(objectCaption(mapped({ heightMeasured: false }))).toBe(
      '2.05 × 0.95 m, shown at a typical height · fits a bed 92 %',
    );
  });
});
