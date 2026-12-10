import { describe, expect, it } from 'vitest';
import { mapProvenance, SITE_MAP_FORMAT } from './mapInView';

describe('where a map came from', () => {
  it('names a robot’s own upload, from its gateway', () => {
    expect(
      mapProvenance({ source: 'RobotMapping', format: SITE_MAP_FORMAT, uploadedBy: 'VRB-0001' }),
    ).toBe('Mapped by its robot (VRB-0001)');
  });

  it('tells a robot’s map an admin imported from a floor plan', () => {
    expect(
      mapProvenance({
        source: 'FloorPlanImport',
        format: SITE_MAP_FORMAT,
        uploadedBy: 'Ada Admin',
      }),
    ).toBe('A robot’s map, imported by Ada Admin');
    expect(
      mapProvenance({
        source: 'FloorPlanImport',
        format: 'vigil-layout/1',
        uploadedBy: 'Ada Admin',
      }),
    ).toBe('From a floor plan imported by Ada Admin');
  });
});
