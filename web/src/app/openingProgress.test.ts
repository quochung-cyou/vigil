import { describe, expect, it } from 'vitest';
import { loadSummary, type LoadItem } from '@/data/load/loadProgress';
import { openingProgress } from './openingProgress';

const item = (over: Partial<LoadItem>): LoadItem => ({
  label: 'The care home night',
  phase: 'download',
  loaded: 0,
  total: null,
  ...over,
});

describe('openingProgress', () => {
  it('is hidden with nothing opening', () => {
    expect(openingProgress(false, loadSummary({}))).toEqual({ visible: false, fraction: null });
  });

  it('sweeps while a route loads, or without a byte count', () => {
    expect(openingProgress(true, loadSummary({}))).toEqual({ visible: true, fraction: null });
    const unknown = loadSummary({ a: item({ loaded: 300 }) });
    expect(openingProgress(false, unknown)).toEqual({ visible: true, fraction: null });
  });

  it('fills by the bytes received, then full while the data is read', () => {
    const half = loadSummary({ a: item({ loaded: 50, total: 100 }) });
    expect(openingProgress(false, half)).toEqual({ visible: true, fraction: 0.5 });
    const reading = loadSummary({ a: item({ phase: 'parse', loaded: 100, total: 100 }) });
    expect(openingProgress(false, reading)).toEqual({ visible: true, fraction: 1 });
  });

  it('hides on a failed load (the page says why)', () => {
    const failed = loadSummary({ a: item({ phase: 'error' }) });
    expect(openingProgress(false, failed).visible).toBe(false);
  });
});
