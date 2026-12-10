import { afterEach, describe, expect, it } from 'vitest';
import { activeTimeline, useTimelineStore, type TimelineSource } from './timelineStore';

const source = (id: string, end: number): TimelineSource => ({
  id,
  range: { start: 0, end },
  startClockS: 7200,
  events: [],
  recordingId: null,
});

afterEach(() => useTimelineStore.setState({ claims: [] }));

describe('timelineStore', () => {
  it('shows the feed unless a page claims the timeline', () => {
    useTimelineStore.getState().setBase(source('feed', 420));
    expect(activeTimeline(useTimelineStore.getState()).id).toBe('feed');
    const release = useTimelineStore.getState().claim(source('wing', 1080));
    expect(activeTimeline(useTimelineStore.getState()).range.end).toBe(1080);
    release();
    expect(activeTimeline(useTimelineStore.getState()).id).toBe('feed');
  });

  it('lets the newest claim win and releases each claim on its own', () => {
    const a = source('a', 10);
    const b = source('b', 20);
    const releaseA = useTimelineStore.getState().claim(a);
    const releaseB = useTimelineStore.getState().claim(b);
    expect(activeTimeline(useTimelineStore.getState())).toBe(b);
    releaseA();
    expect(activeTimeline(useTimelineStore.getState())).toBe(b);
    releaseB();
    expect(useTimelineStore.getState().claims).toHaveLength(0);
  });

  it('a feed update while claimed does not take the timeline back', () => {
    const release = useTimelineStore.getState().claim(source('wing', 1080));
    useTimelineStore.getState().setBase(source('feed', 419.9));
    expect(activeTimeline(useTimelineStore.getState()).id).toBe('wing');
    release();
    expect(activeTimeline(useTimelineStore.getState()).range.end).toBe(419.9);
  });
});
