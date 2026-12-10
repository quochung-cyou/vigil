import { beforeEach, describe, expect, it } from 'vitest';
import type { StaticWorld } from '@/data/feeds/Feed';
import { usePlaybackStore } from './playbackStore';
import { focusResidentId, latestAt, upTo } from './selectors';
import { useSelectionStore } from './selectionStore';
import { useViewStore } from './viewStore';

describe('playbackStore', () => {
  beforeEach(() => {
    usePlaybackStore.setState({
      t: 0,
      playing: false,
      speed: 4,
      loop: false,
      range: { start: 0, end: 100 },
    });
  });

  it('ticks only while playing', () => {
    const s = usePlaybackStore.getState();
    s.tick(0.1);
    expect(usePlaybackStore.getState().t).toBe(0);
    s.play();
    usePlaybackStore.getState().tick(0.1);
    expect(usePlaybackStore.getState().t).toBeCloseTo(0.4);
  });

  it('clamps seeks into the range', () => {
    usePlaybackStore.getState().seek(500);
    expect(usePlaybackStore.getState()).toMatchObject({ t: 100 });
    usePlaybackStore.getState().seekBy(-30);
    expect(usePlaybackStore.getState().t).toBe(70);
  });

  it('rewinds when play is pressed at the end, and keeps t inside a new range', () => {
    usePlaybackStore.setState({ t: 100 });
    usePlaybackStore.getState().toggle();
    expect(usePlaybackStore.getState()).toMatchObject({ t: 0, playing: true });
    usePlaybackStore.setState({ t: 80 });
    usePlaybackStore.getState().setRange({ start: 0, end: 50 });
    expect(usePlaybackStore.getState().t).toBe(50);
  });
});

describe('selection and view stores', () => {
  it('toggles a device selection', () => {
    useSelectionStore.getState().selectDevice('robot');
    expect(useSelectionStore.getState().deviceId).toBe('robot');
    useSelectionStore.getState().selectDevice('robot');
    expect(useSelectionStore.getState().deviceId).toBeNull();
  });

  it('re-applies a preset chosen twice', () => {
    const before = useViewStore.getState().presetNonce;
    useViewStore.getState().setPreset('bedside');
    useViewStore.getState().setPreset('bedside');
    expect(useViewStore.getState().presetNonce).toBe(before + 2);
    const zones = useViewStore.getState().layers.zones;
    useViewStore.getState().toggleLayer('zones');
    expect(useViewStore.getState().layers.zones).toBe(!zones);
  });

  it('starts lean: the alarms on, every other layer off', () => {
    const fresh = useViewStore.getInitialState().layers;
    expect(Object.entries(fresh).filter(([, on]) => on).map(([k]) => k)).toEqual(['alarms']);
  });

  it('steps the render tier down one at a time, never below low, never when pinned', () => {
    useViewStore.setState({ quality: 'high', qualityPinned: false });
    const view = () => useViewStore.getState();
    expect(view().stepDownQuality()).toBe(true);
    expect(view().quality).toBe('medium');
    expect(view().stepDownQuality()).toBe(true);
    expect(view().quality).toBe('low');
    expect(view().stepDownQuality()).toBe(false);
    expect(view().quality).toBe('low');
    view().setQuality('high');
    expect(view().qualityPinned).toBe(true);
    expect(view().stepDownQuality()).toBe(false);
    expect(view().quality).toBe('high');
    useViewStore.setState({ quality: 'high', qualityPinned: false });
  });
});

describe('selectors', () => {
  const items = [{ t: 1 }, { t: 2 }, { t: 3 }];

  it('finds the latest item and the items so far', () => {
    expect(latestAt(items, 2.5)).toEqual({ t: 2 });
    expect(latestAt(items, 0)).toBeNull();
    expect(upTo(items, 2)).toEqual([{ t: 1 }, { t: 2 }]);
    expect(upTo(items, 9)).toBe(items);
  });

  it('falls back to the first resident when the selection is unknown', () => {
    const world = { residents: [{ id: 'r1' }, { id: 'r2' }] } as unknown as StaticWorld;
    expect(focusResidentId(world, null)).toBe('r1');
    expect(focusResidentId(world, 'r2')).toBe('r2');
    expect(focusResidentId(world, 'ghost')).toBe('r1');
    expect(focusResidentId(null, 'r2')).toBeNull();
  });
});
