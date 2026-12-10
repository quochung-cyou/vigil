import { describe, expect, it } from 'vitest';
import { deviceById, parseAssembly } from '@/data/hardware/assembly';
import assemblyText from '../../../public/hardware/assembly.json?raw';
import { DEVICE_OPTIONS } from './deviceOptions';

const published = parseAssembly(JSON.parse(assemblyText));

describe("the Inside panel's device control", () => {
  it('offers only devices the published assembly has parts for, each once', () => {
    for (const o of DEVICE_OPTIONS) {
      expect(deviceById(published, o.value).parts.length, o.value).toBeGreaterThan(0);
    }
    expect(new Set(DEVICE_OPTIONS.map((o) => o.value)).size).toBe(DEVICE_OPTIONS.length);
  });

  it('no longer offers the walker hitch kit', () => {
    // Descoped with walker delivery (2026-11-15): vigil-hw no longer exports it. An export
    // written before then still lists it; the control must not offer it either way.
    expect(DEVICE_OPTIONS.map((o) => o.value as string)).not.toContain('walker-kit');
  });
});
