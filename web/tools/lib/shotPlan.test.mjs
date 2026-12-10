import { describe, expect, it } from 'vitest';
import { buildShotPlan, filterShots, keyMoments, routeShots, shotUrl } from './shotPlan.mjs';

const recording = {
  events: [
    { t: 62.5, kind: 'SittingOnBedEdge', severity: 'Alert' },
    { t: 75.5, kind: 'RobotBroughtAid', severity: 'Info' },
    { t: 137, kind: 'Fall', severity: 'Alarm' },
  ],
  breathing: [{ t: 30 }],
};

describe('shot plan', () => {
  it('derives twin moments from the recording events', () => {
    expect(keyMoments(recording)).toEqual([
      { name: 'bed-edge', t: 68.5 },
      { name: 'walker-delivered', t: 79.5 },
      { name: 'fall-response', t: 149 },
    ]);
  });

  it('waits for the care home’s building on every route that opens it', () => {
    // '/', '/wing' and '/ward' redirect to the care home; its stage says it is ready only
    // with the scene, so the shots wait for the canvas's own marker, never a page shell.
    const careHome = buildShotPlan(recording).filter((s) =>
      ['/', '/wing', '/ward'].includes(s.route),
    );
    expect(careHome.map((s) => s.name)).toEqual(['home', 'ward', 'ward-room', 'points-ward']);
    for (const s of careHome) expect(s.waitFor).toBe('[data-scene-ready="true"]');
  });

  it('covers every page, pausing dashboards at the fall', () => {
    const shots = buildShotPlan(recording);
    const names = shots.map((s) => s.name);
    expect(names).toEqual([
      'home',
      'twin-bed-edge',
      'twin-walker-delivered',
      'twin-fall-response',
      'twin-bedside',
      'ward',
      'ward-room',
      'resident',
      'family',
      'system',
      'system-room-node',
      'system-room-node-board',
      'system-room-node-soc',
      'system-ceiling-radar',
      'system-robot',
      'system-robot-board',
      'system-pendant',
      'hardware',
      'physics',
      'perception',
      'points-twin',
      'points-overview',
      'points-ward',
    ]);
    expect(shots.find((s) => s.name === 'ward')?.query).toEqual({ t: '149.0', paused: '1' });
    expect(shots.find((s) => s.name === 'physics')?.query).toEqual({ t: '35.0', paused: '1' });
  });

  it('still shoots the twin without a recording', () => {
    expect(buildShotPlan(null).map((s) => s.name)).toContain('twin');
  });

  it('builds hash-router URLs and filters by name prefix', () => {
    const [home, twin] = buildShotPlan(recording);
    expect(shotUrl('http://localhost:4173', home)).toBe('http://localhost:4173/#/?still=1');
    expect(shotUrl('http://x/', twin)).toBe('http://x/#/twin?t=68.5&paused=1&still=1');
    const shots = buildShotPlan(recording);
    expect(filterShots(shots, 'twin').length).toBe(4);
    expect(filterShots(shots, 'ward, physics').map((s) => s.name)).toEqual([
      'ward',
      'ward-room',
      'physics',
    ]);
    expect(filterShots(shots, '')).toBe(shots);
  });

  it('shoots routes named on the command line, with their query', () => {
    const [home, family] = routeShots([
      'care-home=/t/demo/s/site-1',
      'apt-3-family=/t/demo/a/apt-3?lens=family&t=120.0',
    ]);
    expect(home).toMatchObject({ name: 'care-home', route: '/t/demo/s/site-1', query: {} });
    expect(family).toMatchObject({
      name: 'apt-3-family',
      route: '/t/demo/a/apt-3',
      query: { lens: 'family', t: '120.0' },
    });
    expect(shotUrl('http://localhost:4173', family)).toBe(
      'http://localhost:4173/#/t/demo/a/apt-3?lens=family&t=120.0&still=1',
    );
    expect(() => routeShots(['/t/demo'])).toThrow(/expected name=/);
    expect(() => routeShots(['x=t/demo'])).toThrow(/expected name=/);
  });
});
