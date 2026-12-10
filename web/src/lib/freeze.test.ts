import { describe, expect, it } from 'vitest';
import { deepFreeze, devFreeze } from './freeze';

describe('deepFreeze', () => {
  it('freezes every object and array under the value, so writes throw', () => {
    const v = deepFreeze({ meta: { durationS: 60 }, frames: [{ t: 0, people: [{ id: 'a' }] }] });
    expect(() => {
      v.meta.durationS = 1;
    }).toThrow(TypeError);
    expect(() => v.frames.push({ t: 1, people: [] })).toThrow(TypeError);
    expect(() => {
      (v.frames[0]!.people[0] as { id: string }).id = 'b';
    }).toThrow(TypeError);
    expect(v.frames[0]!.people[0]!.id).toBe('a');
  });

  it('leaves typed arrays writable, and handles shared and cyclic structure', () => {
    const shared = { x: 1 };
    const cyclic: { self?: unknown; a: unknown; b: unknown; samples: Float32Array } = {
      a: shared,
      b: shared,
      samples: new Float32Array(2),
    };
    cyclic.self = cyclic;
    deepFreeze(cyclic);
    expect(Object.isFrozen(shared)).toBe(true);
    expect(Object.isFrozen(cyclic)).toBe(true);
    cyclic.samples[0] = 3;
    expect(cyclic.samples[0]).toBe(3);
  });

  it('reaches under an object someone else froze shallowly', () => {
    const inner = { n: 1 };
    const outer = Object.freeze({ inner });
    deepFreeze(outer);
    expect(Object.isFrozen(inner)).toBe(true);
  });
});

describe('devFreeze', () => {
  it('freezes in dev and test builds', () => {
    expect(import.meta.env.DEV).toBe(true);
    expect(Object.isFrozen(devFreeze({ a: [1] }).a)).toBe(true);
  });
});
