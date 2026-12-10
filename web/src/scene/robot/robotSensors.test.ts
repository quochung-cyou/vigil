import { describe, expect, it } from 'vitest';
import type { SensorSpec } from '@/data/contract';
import { designGeometry } from './designFixture';
import { robotDimensions } from './robotDimensions';
import { bodyMountPoint, isAllRound, isHeadMounted, sensorAzimuth } from './robotSensors';

const dims = robotDimensions(designGeometry);

const sensor = (mount: SensorSpec['mount'], axis: SensorSpec['axis'], fovH = 87): SensorSpec => ({
  id: 's',
  kind: 'DepthCamera',
  device: 'robot',
  part: 'p',
  mount,
  axis,
  fovDeg: [fovH, 58],
  rangeM: 4,
  facts: [],
});

describe('robot sensor placement', () => {
  it('splits head and body sensors at the base top', () => {
    expect(isHeadMounted(sensor([0, 0, 1.13], [1, 0, 0]), dims)).toBe(true);
    expect(isHeadMounted(sensor([0.2, 0, 0.28], [1, 0, 0]), dims)).toBe(false);
  });

  it('seats a forward sensor on the front of the shell', () => {
    const [x, y, z] = bodyMountPoint(sensor([0.2, 0, 0.28], [1, 0, 0]), dims);
    expect(x).toBeCloseTo(0.23);
    expect(y).toBeCloseTo(0.28);
    expect(Math.abs(z)).toBeLessThan(1e-9);
  });

  it('follows the axis heading, left being scene −z', () => {
    const s = sensor([0, 0.1, 0.2], [0, 1, 0]);
    expect(sensorAzimuth(s)).toBeCloseTo(Math.PI / 2);
    expect(bodyMountPoint(s, dims)[2]).toBeCloseTo(-0.23);
  });

  it('recognises 360° scanners', () => {
    expect(isAllRound(sensor([0, 0, 0.3], [1, 0, 0], 360))).toBe(true);
    expect(isAllRound(sensor([0, 0, 0.3], [1, 0, 0]))).toBe(false);
  });
});
