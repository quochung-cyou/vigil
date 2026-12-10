import { describe, expect, it } from 'vitest';
import type { RegisteredSensor } from '@/data/contract';
import { coverageWords } from './mapInView';

const sensor = (kind: RegisteredSensor['kind'], deviceId: string): RegisteredSensor => ({
  sensorId: `${deviceId}-camera`,
  deviceId,
  kind,
  position: [3.1, 0.4, 2.36],
  axis: [0, 0, -1],
  right: [1, 0, 0],
  down: [0, -1, 0],
  method: 'installer survey (nominal axis)',
  residual: 2,
  residualUnit: 'cm',
  observations: 1,
});

describe('the coverage caption', () => {
  it('names each fixed sensor drawn, how it was placed and its error, then how to read the tints', () => {
    expect(coverageWords([sensor('CeilingCamera', 'VRN-D0001')])).toBe(
      'Coverage of the ceiling camera VRN-D0001, placed by installer survey (nominal axis) ± 2 cm: ' +
        'tinted where it sees the floor or furniture, grey where a wall or furniture hides it.',
    );
  });

  it('says nothing for no sensor, nor for the robot’s own, which are not drawn', () => {
    expect(coverageWords([])).toBe('');
    expect(coverageWords([sensor('DepthCamera', 'VRB-0001')])).toBe('');
  });
});
