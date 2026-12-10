import { describe, expect, it } from 'vitest';
import { shownMessage } from './eventMessage';

describe('shownMessage', () => {
  it('drops a parenthetical on what is not built yet, and nothing else', () => {
    expect(shownMessage('Robot with the resident (two-way audio: not implemented yet)')).toBe(
      'Robot with the resident',
    );
    expect(shownMessage('Robot with the resident')).toBe('Robot with the resident');
    const product =
      "Robot checks breathing where its head radar may not follow awake breathing: 0.61 of the chest's motion along its line, above the 0.40 its 20 Hz frames follow (asleep breaths are faster still)";
    expect(shownMessage(product)).toBe(product);
    expect(shownMessage('On the floor: possible fall')).toBe('On the floor: possible fall');
  });
});
