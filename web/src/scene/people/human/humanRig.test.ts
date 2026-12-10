import { describe, expect, it } from 'vitest';
import type { PersonState } from '@/data/contract';
import {
  HUMANS,
  LODS,
  parseHumansManifest,
  RESIDENT_CHARACTERS,
  STAFF_CHARACTERS,
  supportLift,
} from './humanManifest';
import rawManifest from './manifest.json';
import {
  characterFor,
  clipFor,
  dampAngle,
  figureYaw,
  lodForLevel,
  MAX_WALK_TIME_SCALE,
  smoothSpeed,
  walkTimeScale,
  WALK_CLIPS,
} from './humanRig';

describe('lodForLevel', () => {
  it('follows the scene detail level: full, reduced, far', () => {
    expect(lodForLevel(0)).toBe('lod0');
    expect(lodForLevel(1)).toBe('lod1');
    expect(lodForLevel(2)).toBe('lod2');
  });

  it('names a distinct file for every LOD of every character', () => {
    for (const c of Object.values(HUMANS)) {
      for (const lod of LODS) expect(c.file[lod]).toMatch(/\.glb$/);
      expect(new Set(LODS.map((l) => c.file[l])).size).toBe(LODS.length);
    }
  });
});

const STATES: PersonState[] = [
  'LyingInBed',
  'SittingInBed',
  'SittingOnBedEdge',
  'SittingInChair',
  'SittingInWheelchair',
  'Standing',
  'WalkingWithAid',
  'Walking',
  'Kneeling',
  'SittingOnFloor',
  'LyingOnFloor',
  'OutOfView',
  'InBathroom',
  'InCommonArea',
];

describe('clipFor', () => {
  it('follows the INTEGRATION.md table', () => {
    expect(clipFor('LyingInBed', 'Resident')).toBe('LyingInBed');
    expect(clipFor('SittingInWheelchair', 'Resident')).toBe('SittingInChair');
    expect(clipFor('Standing', 'Resident')).toBe('Standing');
    expect(clipFor('Standing', 'Staff')).toBe('StandingUpright');
    expect(clipFor('Walking', 'Resident')).toBe('Walking');
    expect(clipFor('Walking', 'Staff')).toBe('WalkingBrisk');
    expect(clipFor('Kneeling', 'Resident')).toBe('Kneeling');
    expect(clipFor('Kneeling', 'Staff')).toBe('KneelToHelp');
    expect(clipFor('LyingOnFloor', 'Resident')).toBe('LyingOnFloor');
  });

  it('maps every state to a clip every character file carries', () => {
    for (const role of ['Resident', 'Staff', 'Visitor'] as const) {
      for (const state of STATES) {
        const clip = clipFor(state, role);
        expect(HUMANS[characterFor('x', role)].clips).toContain(clip);
      }
    }
  });
});

describe('characterFor', () => {
  it('draws staff as staff and residents as residents, fixed per id', () => {
    const staff: readonly string[] = STAFF_CHARACTERS;
    const residents: readonly string[] = RESIDENT_CHARACTERS;
    for (let i = 1; i <= 40; i++) {
      expect(staff).toContain(characterFor(`staff-${i}`, 'Staff'));
      expect(residents).toContain(characterFor(`resident-${i}`, 'Resident'));
      expect(residents).toContain(characterFor(`visitor-${i}`, 'Visitor'));
    }
    const a = characterFor('resident-3', 'Resident');
    expect(characterFor('resident-3', 'Resident')).toBe(a);
  });

  it('uses every character across a care home', () => {
    const models = new Set([
      ...Array.from({ length: 40 }, (_, i) => characterFor(`resident-${i + 1}`, 'Resident')),
      ...Array.from({ length: 40 }, (_, i) => characterFor(`staff-${i + 1}`, 'Staff')),
    ]);
    expect(models.size).toBe(RESIDENT_CHARACTERS.length + STAFF_CHARACTERS.length);
  });
});

describe('walkTimeScale', () => {
  const gait = HUMANS.resident_female.gait.Walking;

  it('is measured speed over the clip speed, so feet do not slide', () => {
    expect(gait).toBeDefined();
    expect(walkTimeScale(gait!.speedMps, gait)).toBeCloseTo(1, 9);
    expect(walkTimeScale(gait!.speedMps / 2, gait)).toBeCloseTo(0.5, 9);
  });

  it('stops at standstill and clamps fast motion', () => {
    expect(walkTimeScale(0, gait)).toBe(0);
    expect(walkTimeScale(50, gait)).toBe(MAX_WALK_TIME_SCALE);
    expect(walkTimeScale(1, undefined)).toBe(0);
  });

  it('has a gait for every walk clip of every character', () => {
    for (const c of Object.values(HUMANS))
      for (const clip of WALK_CLIPS) expect(c.gait[clip]?.speedMps).toBeGreaterThan(0);
  });
});

describe('figureYaw and dampAngle', () => {
  it('turns a +Z-facing figure to the simulator heading', () => {
    // yaw 0 faces world +x = scene +x: rotating +Z by pi/2 about +Y gives +X.
    expect(figureYaw(0)).toBeCloseTo(Math.PI / 2, 12);
  });

  it('turns along the shorter arc', () => {
    const next = dampAngle(Math.PI - 0.1, -Math.PI + 0.1, 1000, 1);
    expect(Math.cos(next - (-Math.PI + 0.1))).toBeCloseTo(1, 6);
    const half = dampAngle(0, 1, Math.LN2, 1);
    expect(half).toBeCloseTo(0.5, 9);
  });
});

describe('smoothSpeed', () => {
  it('converges to the measured speed and ignores seeks', () => {
    let s = 0;
    for (let i = 0; i < 200; i += 1) s = smoothSpeed(s, 0.6, 0.016, 0.25, 5);
    expect(s).toBeCloseTo(0.6, 3);
    expect(smoothSpeed(0.6, 40, 0.016, 0.25, 5)).toBe(0.6);
  });
});

describe('parseHumansManifest', () => {
  it('rejects a manifest without a character', () => {
    expect(() => parseHumansManifest({ characters: {} }, { characters: {} })).toThrow(/resident_female/);
  });

  it('rejects a lift file without a clip the character carries', () => {
    expect(() => parseHumansManifest(rawManifest, { characters: {} })).toThrow(/breath_lift\.resident_female/);
  });
});

describe('supportLift', () => {
  it('is linear in the excursions and zero standing', () => {
    expect(supportLift('resident_female', [{ clip: 'Standing', weight: 1 }], 0.01, 0.01)).toBe(0);
    const prone = (c: number, a: number) => supportLift('resident_female', [{ clip: 'LyingProne', weight: 1 }], c, a);
    // Prone the front rests on the mattress: the body rises as it breathes.
    expect(prone(0.004, 0)).toBeGreaterThan(0.001);
    expect(prone(0.004, 0.002)).toBeCloseTo(prone(0.004, 0) + prone(0, 0.002), 12);
  });
});
