import { describe, expect, it } from 'vitest';
import {
  appFrames,
  frameKey,
  libraryFrames,
  nearestAppTime,
  selfTimeBreakdown,
  sliceProfile,
  stackKey,
  topCounts,
  topSelfTime,
  topTotalTime,
} from './probeTrace.mjs';

const STACK = [
  'Error',
  '    at WebGL2RenderingContext.wrappedCreate (<anonymous>:70:7)',
  '    at WebGLBufferRenderer.createBuffer (http://localhost:5173/node_modules/.vite/deps/three.js?v=1:120:9)',
  '    at updateTrail (http://localhost:5173/src/scene/robot/Trail.tsx?t=171:42:17)',
  '    at http://localhost:5173/src/scene/frame/useSceneFrame.ts:12:5',
  '    at Robot (http://localhost:5173/src/scene/robot/Robot.tsx:88:3)',
  '    at App (http://localhost:5173/src/app/App.tsx:9:1)',
].join('\n');

describe('appFrames', () => {
  it('keeps app frames only, without query strings or columns', () => {
    expect(appFrames(STACK)).toEqual([
      'updateTrail /src/scene/robot/Trail.tsx:42',
      '<anonymous> /src/scene/frame/useSceneFrame.ts:12',
      'Robot /src/scene/robot/Robot.tsx:88',
    ]);
  });

  it('honours depth and returns nothing for library-only stacks', () => {
    expect(appFrames(STACK, 1)).toEqual(['updateTrail /src/scene/robot/Trail.tsx:42']);
    expect(appFrames('Error\n    at x (http://h/node_modules/three/src/a.js:1:1)')).toEqual([]);
  });
});

describe('stackKey', () => {
  it('joins frames, or labels entries without app frames', () => {
    expect(stackKey({ stack: STACK }, 2)).toBe(
      'updateTrail /src/scene/robot/Trail.tsx:42 <- <anonymous> /src/scene/frame/useSceneFrame.ts:12',
    );
    expect(stackKey({ stack: '' })).toBe('(no app frame)');
    const lib = [
      'Error',
      '    at WebGL2RenderingContext.wrappedCreate (<anonymous>:70:7)',
      '    at setupRenderTarget (http://h/node_modules/.vite/deps/three.module-x.js?v=1:120:9)',
      '    at EffectComposer.setSize (http://h/node_modules/.vite/deps/postprocessing.js?v=1:44:3)',
    ].join('\n');
    expect(libraryFrames(lib)).toEqual([
      'setupRenderTarget three.module-x.js:120',
      'EffectComposer.setSize postprocessing.js:44',
    ]);
    expect(stackKey({ stack: lib }, 1)).toBe('[lib] setupRenderTarget three.module-x.js:120');
  });
});

describe('topCounts', () => {
  it('sorts by count, then key, and limits rows', () => {
    const rows = topCounts(['b', 'a', 'b', 'c', 'a', 'b'], (x) => x, 2);
    expect(rows).toEqual([
      { key: 'b', count: 3 },
      { key: 'a', count: 2 },
    ]);
  });
});

describe('topSelfTime', () => {
  const fn = (id, functionName, url, lineNumber) => ({
    id,
    callFrame: { functionName, url, lineNumber },
  });
  const profile = {
    nodes: [
      fn(1, '(root)', '', -1),
      fn(2, '(idle)', '', -1),
      fn(3, 'buildModel', 'http://h/src/scene/ward/WardApartment.tsx?t=1', 41),
      fn(4, 'commitRoot', 'http://h/node_modules/.vite/deps/react-dom.js?v=2', 9),
    ],
    // One sample per ms: 3 idle, 5 in buildModel, 2 in commitRoot.
    samples: [2, 2, 2, 3, 3, 3, 3, 3, 4, 4],
    timeDeltas: [1000, 1000, 1000, 1000, 1000, 1000, 1000, 1000, 1000, 1000],
  };

  it('ranks functions by self time, skipping idle', () => {
    const top = topSelfTime(profile);
    expect(top.map((t) => t.key)).toEqual([
      'buildModel src/scene/ward/WardApartment.tsx:42',
      'commitRoot node_modules/.vite/deps/react-dom.js:10',
    ]);
    expect(top[0].ms).toBeCloseTo(5, 6);
    expect(top[0].share).toBeCloseTo(5 / 7, 6);
  });

  it('is empty for an empty profile', () => {
    expect(topSelfTime({})).toEqual([]);
  });

  it('names frames through a resolver (a build mapped to its sources)', () => {
    const resolve = (f) =>
      f.functionName === 'commitRoot'
        ? { name: 'commitRootImpl', source: 'node_modules/react-dom/x.js', line: 7 }
        : null;
    expect(topSelfTime(profile, 12, resolve).map((t) => t.key)).toEqual([
      'buildModel src/scene/ward/WardApartment.tsx:42',
      'commitRootImpl node_modules/react-dom/x.js:7',
    ]);
  });
});

describe('frameKey', () => {
  it('keeps the bundle’s own name when the map has none', () => {
    const f = { functionName: 'a', url: 'http://h/assets/index-x.js', lineNumber: 0 };
    expect(frameKey(f, () => ({ name: undefined, source: 'src/app/App.tsx', line: 3 }))).toBe(
      'a src/app/App.tsx:3',
    );
    expect(frameKey(f)).toBe('a http://h/assets/index-x.js:1');
  });
});

describe('topTotalTime', () => {
  const fn = (id, functionName, url, children = []) => ({
    id,
    callFrame: { functionName, url, lineNumber: 0 },
    children,
  });
  // root -> load (src) -> parse (native); root -> draw (src); one sample per ms.
  const profile = {
    nodes: [
      fn(1, '(root)', '', [2, 4, 5]),
      fn(2, 'load', 'http://h/src/data/load.ts', [3]),
      fn(3, 'parse', ''),
      fn(4, 'draw', 'http://h/src/scene/draw.ts'),
      fn(5, '(idle)', ''),
    ],
    samples: [3, 3, 3, 2, 4, 5, 5],
    timeDeltas: [1000, 1000, 1000, 1000, 1000, 1000, 1000],
  };
  it('charges a function for everything it called, idle left out', () => {
    const top = topTotalTime(profile, 12, null, (k) => k.includes(' src/'));
    expect(top.map((t) => [t.key, t.ms])).toEqual([
      ['load src/data/load.ts:1', 4],
      ['draw src/scene/draw.ts:1', 1],
    ]);
    expect(top[0].share).toBeCloseTo(4 / 5, 6);
  });
});

describe('nearestAppTime', () => {
  const fn = (id, functionName, url, children = []) => ({
    id,
    callFrame: { functionName, url, lineNumber: 0 },
    children,
  });
  // root -> render (lib) -> pick (src) -> bounds (lib); root -> loop (lib); one sample per ms.
  const profile = {
    nodes: [
      fn(1, '(root)', '', [2, 5]),
      fn(2, 'render', 'http://h/node_modules/three/x.js', [3]),
      fn(3, 'pick', 'http://h/src/scene/pick.ts', [4]),
      fn(4, 'bounds', 'http://h/node_modules/three/x.js'),
      fn(5, 'loop', 'http://h/node_modules/three/x.js'),
    ],
    samples: [4, 4, 4, 3, 5, 2],
    timeDeltas: Array(6).fill(1000),
  };
  it('charges library work to the app function that called it', () => {
    const top = nearestAppTime(profile, 12, null, (k) => k.includes(' src/'));
    expect(top.map((t) => [t.key, t.ms])).toEqual([
      ['pick src/scene/pick.ts:1', 4],
      ['(no app frame)', 2],
    ]);
  });
});

describe('sliceProfile', () => {
  it('keeps the samples of a time window, with their own weights', () => {
    const profile = {
      nodes: [
        { id: 1, callFrame: { functionName: 'a', url: 'http://h/src/a.ts', lineNumber: 0 } },
        { id: 2, callFrame: { functionName: 'b', url: 'http://h/src/b.ts', lineNumber: 0 } },
      ],
      startTime: 1000,
      // Samples at 2000, 3000, 4000, 5000 µs.
      samples: [1, 2, 2, 1],
      timeDeltas: [1000, 1000, 1000, 1000],
    };
    const s = sliceProfile(profile, 2500, 4500);
    expect(s.samples).toEqual([2, 2]);
    expect(topSelfTime(s).map((t) => [t.key, t.ms])).toEqual([['b src/b.ts:1', 1]]);
    expect(sliceProfile(profile, 9000, 9500).samples).toEqual([]);
  });
});

describe('selfTimeBreakdown', () => {
  const fn = (id, functionName, url = '') => ({
    id,
    callFrame: { functionName, url, lineNumber: 0 },
  });
  it('splits sampled time into WebGL, GC, JSON, app, library, program and other native', () => {
    const profile = {
      nodes: [
        fn(1, 'getShaderInfoLog'),
        fn(2, '(garbage collector)'),
        fn(3, 'parse'),
        fn(4, 'build', 'http://h/src/scene/a.ts'),
        fn(5, 'render', 'http://h/node_modules/three/build/three.module.js'),
        fn(6, '(program)'),
        fn(7, 'digest'),
        fn(8, '(idle)'),
      ],
      samples: [1, 1, 2, 3, 4, 4, 4, 5, 6, 7, 8],
      timeDeltas: Array(11).fill(1000),
    };
    expect(selfTimeBreakdown(profile)).toEqual({
      webgl: 2,
      gc: 1,
      json: 1,
      app: 3,
      library: 1,
      program: 1,
      native: 1,
    });
  });
});
