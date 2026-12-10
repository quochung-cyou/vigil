import { describe, expect, it } from 'vitest';
import { MENU_GAP, MENU_WIDTH, menuPlace } from './menuPlace';

describe('where the organisation menu opens', () => {
  it('beside its button in the rail, as before', () => {
    // The rail's switcher: 8 px in from the left, 64 px wide.
    const rail = { top: 70, right: 72, bottom: 140, left: 8 };
    expect(menuPlace(rail, 1600)).toEqual({ top: 70, left: 80 });
    expect(menuPlace(rail, 760)).toEqual({ top: 70, left: 80 });
  });

  it("under its button on a phone, where the button spans the menu's sheet", () => {
    const sheet = { top: 72, right: 374, bottom: 116, left: 16 };
    expect(menuPlace(sheet, 390)).toEqual({ top: 116 + MENU_GAP, left: 16 });
  });

  it('inside the viewport, however narrow', () => {
    const near = { top: 72, right: 300, bottom: 116, left: 200 };
    expect(menuPlace(near, 390)).toEqual({ top: 124, left: 390 - MENU_WIDTH - MENU_GAP });
    expect(menuPlace({ top: 0, right: 10, bottom: 40, left: 0 }, 290)).toEqual({
      top: 48,
      left: MENU_GAP,
    });
  });
});
