import { describe, expect, it } from 'vitest';
import { createIdleQueue, FALLBACK_GAP_MS, IDLE_TIMEOUT_MS } from './idle';

/** A host whose idle callbacks run when the test says so. */
function fakeHost(withIdle: boolean) {
  const waiting: { cb: () => void; arg: unknown }[] = [];
  const host = {
    setTimeout: (cb: () => void, ms: number) => waiting.push({ cb, arg: ms }),
    ...(withIdle
      ? {
          requestIdleCallback: (cb: () => void, options?: { timeout: number }) =>
            waiting.push({ cb, arg: options?.timeout }),
        }
      : {}),
  };
  const step = () => waiting.shift()?.cb();
  return { host, waiting, step };
}

describe('idle queue', () => {
  it('runs one task per idle period, in order', () => {
    const { host, waiting, step } = fakeHost(true);
    const onIdle = createIdleQueue(host);
    const ran: string[] = [];
    onIdle(() => ran.push('a'));
    onIdle(() => ran.push('b'));
    expect(waiting).toHaveLength(1);
    expect(waiting[0]?.arg).toBe(IDLE_TIMEOUT_MS);
    step();
    expect(ran).toEqual(['a']);
    step();
    expect(ran).toEqual(['a', 'b']);
    expect(waiting).toHaveLength(0);
  });

  it('drops a cancelled task and falls back to a timeout without requestIdleCallback', () => {
    const { host, waiting, step } = fakeHost(false);
    const onIdle = createIdleQueue(host);
    const ran: string[] = [];
    const cancel = onIdle(() => ran.push('a'));
    onIdle(() => ran.push('b'));
    expect(waiting[0]?.arg).toBe(FALLBACK_GAP_MS);
    cancel();
    step();
    expect(ran).toEqual(['b']);
  });
});
