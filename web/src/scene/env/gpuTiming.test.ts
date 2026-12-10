import { describe, expect, it } from 'vitest';
import { gpuTimingLine, gpuTimingRequested, percentileMs } from './gpuTiming';

describe('gpuTimingRequested', () => {
  it('reads the flag from the hash-router query or the page query', () => {
    expect(gpuTimingRequested('#/twin?quality=low&gpuTiming=1', '')).toBe(true);
    expect(gpuTimingRequested('', '?gpuTiming=1')).toBe(true);
    expect(gpuTimingRequested('#/twin?quality=low', '')).toBe(false);
    expect(gpuTimingRequested('#/twin', '')).toBe(false);
  });
});

describe('percentileMs and gpuTimingLine', () => {
  it('summarises a sample', () => {
    const s = [4, 1, 3, 2, 10];
    expect(percentileMs(s, 50)).toBe(3);
    expect(percentileMs(s, 95)).toBe(10);
    expect(Number.isNaN(percentileMs([], 50))).toBe(true);
    expect(gpuTimingLine(s)).toBe('gpu-timing: n=5 p50=3.00ms p95=10.00ms max=10.00ms');
  });
});
