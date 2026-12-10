import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type * as Source from './source';

// The health probe, scripted per call: true when the service answers.
const answers: boolean[] = [];
const probeLive = vi.fn(() => Promise.resolve(answers.shift() ?? false));
vi.mock('./source', async (actual) => ({
  ...(await actual<typeof Source>()),
  probeLive,
}));

const { LIVE_REPROBE_S, LIVE_RETRY_S, useSession } = await import('./session');

/** Let pending promises run, then move the fake clock. */
async function wait(s: number) {
  await vi.advanceTimersByTimeAsync(s * 1000);
}

describe('finding the live service', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    answers.length = 0;
    probeLive.mockClear();
    useSession.setState({ live: 'unknown' });
    // The account and organisations are not this test's subject.
    useSession.setState({ refresh: () => Promise.resolve() });
  });
  afterEach(() => vi.useRealTimers());

  it('retries a missed probe before calling it unavailable, then is found on a later try', async () => {
    answers.push(false, false, true);
    const run = useSession.getState().checkLive();
    expect(useSession.getState().live).toBe('checking');
    await wait(LIVE_RETRY_S[0]! + LIVE_RETRY_S[1]!);
    await run;
    expect(useSession.getState().live).toBe('available');
    expect(probeLive).toHaveBeenCalledTimes(3);
  });

  it('is unavailable only after every retry, then probes quietly until it answers', async () => {
    const run = useSession.getState().checkLive();
    await wait(LIVE_RETRY_S.reduce((a, b) => a + b, 0));
    await run;
    expect(useSession.getState().live).toBe('unavailable');
    expect(probeLive).toHaveBeenCalledTimes(1 + LIVE_RETRY_S.length);
    // The quiet re-probe keeps `unavailable` (no flicker) until one answers.
    await wait(LIVE_REPROBE_S);
    expect(useSession.getState().live).toBe('unavailable');
    answers.push(true);
    await wait(LIVE_REPROBE_S);
    expect(useSession.getState().live).toBe('available');
  });

  it('runs one probe at a time however many pages ask, and stops once available', async () => {
    answers.push(true);
    await Promise.all([useSession.getState().checkLive(), useSession.getState().checkLive()]);
    expect(probeLive).toHaveBeenCalledTimes(1);
    await useSession.getState().checkLive();
    expect(probeLive).toHaveBeenCalledTimes(1);
  });

  it('tries again at once on "Try again" after it was unavailable', async () => {
    useSession.setState({ live: 'unavailable' });
    answers.push(true);
    await useSession.getState().checkLive();
    expect(useSession.getState().live).toBe('available');
  });
});
