import { describe, expect, it } from 'vitest';
import { safeNext } from './nextPath';

describe('safeNext', () => {
  it('keeps app paths with their query', () => {
    expect(safeNext('/pair?serial=VRB-1&code=AB&kind=Robot')).toBe(
      '/pair?serial=VRB-1&code=AB&kind=Robot',
    );
    expect(safeNext('/t/rosewood/onboarding?step=devices')).toBe(
      '/t/rosewood/onboarding?step=devices',
    );
  });

  it('refuses anything that could leave the app', () => {
    for (const bad of [
      null,
      '',
      'https://evil.example/',
      '//evil.example/x',
      '/\\evil.example',
      'javascript:alert(1)',
      '/javascript:alert(1)',
      'pair?serial=1',
      '/x\ny',
    ]) {
      expect(safeNext(bad)).toBeNull();
    }
  });
});
