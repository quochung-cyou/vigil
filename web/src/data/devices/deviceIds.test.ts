import { describe, expect, it } from 'vitest';
import { deviceRole } from './deviceIds';

describe('device roles', () => {
  it('names the installation and every apartment renaming of it', () => {
    expect(deviceRole('ceiling-node-1')).toBe('ceiling-node');
    expect(deviceRole('ceiling-node-8')).toBe('ceiling-node');
    expect(deviceRole('robot')).toBe('robot');
    expect(deviceRole('robot-3')).toBe('robot');
  });

  it('is null for what is not a device of the installation, sensor ids included', () => {
    const ids = [
      'staff-app',
      'gateway-7',
      'robot-radar',
      'robot-depth',
      'ceiling-radar',
      'ceiling-node',
    ];
    for (const id of ids) expect(deviceRole(id), id).toBeNull();
  });
});
