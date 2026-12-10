import { describe, expect, it } from 'vitest';
import type { AlarmView } from '@/data/contract';
import { needsPostFallChecks } from './postFall';

const call = (headlineKind: AlarmView['headlineKind'], fell: boolean) => ({ headlineKind, fell });

describe("the staff app's resolve form", () => {
  it('asks for the post-fall checks when the call raised a fall, whatever its headline (N-62)', () => {
    expect(needsPostFallChecks(call('Fall', true))).toBe(true);
    // Apartment 1 of the showcase night under the earlier headline rule: a call
    // for walking without the aid, acknowledged, then the resident fell. The
    // room node refuses to resolve it without the checks, so the form asks.
    expect(needsPostFallChecks(call('WalkingWithoutAid', true))).toBe(true);
    expect(needsPostFallChecks(call('WalkingWithoutAid', false))).toBe(false);
    expect(needsPostFallChecks(call('BedExit', false))).toBe(false);
  });
});
