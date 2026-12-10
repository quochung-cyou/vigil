import { describe, expect, it } from 'vitest';
import { alsoActive, demoGroups } from './navItems';

describe('the Demo nav', () => {
  it('has the care home and no resident item: the resident view opens from the care home', () => {
    const items = demoGroups('site-1').flatMap((g) => g.items);
    expect(items.map((i) => i.label)).not.toContain('Resident');
    expect(items.some((i) => i.to.startsWith('/t/demo/a'))).toBe(false);
    const home = items.find((i) => i.label === 'Care home');
    expect(home?.to).toBe('/t/demo/s/site-1');
  });

  it('keeps the care home lit while a resident view opened from it is shown', () => {
    const home = demoGroups('site-1')
      .flatMap((g) => g.items)
      .find((i) => i.label === 'Care home');
    expect(home && alsoActive(home, '/t/demo/a/apt-3')).toBe(true);
    expect(home && alsoActive(home, '/system')).toBe(false);
  });

  it('shows the care home without a link until the Demo has loaded', () => {
    const home = demoGroups(null)
      .flatMap((g) => g.items)
      .find((i) => i.label === 'Care home');
    expect(home?.disabled).toBeTruthy();
  });
});
