import { describe, expect, it } from 'vitest';
import { anyRoomLight } from './roomLights';

describe('anyRoomLight', () => {
  it('is false when every frame keeps the room lights off', () => {
    expect(anyRoomLight([{ roomLight: 0 }, { roomLight: 0 }])).toBe(false);
    expect(anyRoomLight([])).toBe(false);
  });

  it('is true as soon as one frame turns them on', () => {
    expect(anyRoomLight([{ roomLight: 0 }, { roomLight: 0.4 }])).toBe(true);
  });
});
