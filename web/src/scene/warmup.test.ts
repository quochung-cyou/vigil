// @vitest-environment jsdom
import {
  CanvasTexture,
  Group,
  Mesh,
  MeshStandardMaterial,
  ShaderMaterial,
  Texture,
  VideoTexture,
} from 'three';
import { describe, expect, it } from 'vitest';
import {
  createWarmup,
  newWork,
  texturesOf,
  warmupStep,
  WARMUP_QUIET_STEPS,
  type WarmupOps,
} from './warmup';

/** A texture with an image, as a loaded one has. */
function loaded(): Texture {
  const t = new Texture();
  t.image = { width: 4, height: 4 };
  return t;
}

/** Ops that count calls; each program is ready after `readyAfter` checks. */
function fakeOps(readyAfter = 0) {
  const calls = { compile: 0, textures: [] as Texture[], finished: 0 };
  const programs = new Map<object, object>();
  const ops: WarmupOps = {
    compileScene: () => (calls.compile += 1),
    initTexture: (t) => calls.textures.push(t),
    programsOf: (m) => {
      let id = programs.get(m);
      if (!id) programs.set(m, (id = {}));
      let checks = 0;
      return [
        {
          id,
          ready: () => (checks += 1) > readyAfter,
          finish: () => (calls.finished += 1),
        },
      ];
    },
  };
  return { ops, calls };
}

/** A clock that moves `stepMs` every time it is read. */
function clock(stepMs: number) {
  let t = 0;
  return () => (t += stepMs);
}

function scene(materials: MeshStandardMaterial[]) {
  const g = new Group();
  for (const m of materials) g.add(new Mesh(undefined, m));
  return g;
}

describe('texturesOf', () => {
  it('lists a material’s loaded maps and shader uniforms, never video or empty textures', () => {
    const map = loaded();
    const m = new MeshStandardMaterial({ map, normalMap: new Texture() });
    expect(texturesOf(m)).toEqual([map]);
    const u = loaded();
    const shader = new ShaderMaterial({ uniforms: { a: { value: u }, b: { value: 1 } } });
    expect(texturesOf(shader)).toEqual([u]);
    const video = new VideoTexture(document.createElement('video'));
    expect(texturesOf(new MeshStandardMaterial({ map: video }))).toEqual([]);
  });
});

describe('newWork', () => {
  it('finds each material and texture once, hidden objects included', () => {
    const t = loaded();
    const a = new MeshStandardMaterial({ map: t });
    const s = scene([a, a, new MeshStandardMaterial()]);
    (s.children[1] as Mesh).visible = false;
    const seenM = new WeakSet<never>();
    const seenT = new WeakSet<never>();
    const first = newWork(s, seenM, seenT);
    expect(first.materials).toHaveLength(2);
    expect(first.textures).toEqual([t]);
  });
});

describe('warmupStep', () => {
  it('spreads the work over frames within the budget, and always moves', () => {
    const textures = [loaded(), loaded(), loaded()];
    const s = scene(textures.map((map) => new MeshStandardMaterial({ map })));
    const { ops, calls } = fakeOps();
    const state = createWarmup();
    // Each clock read advances 5 ms against an 8 ms budget: one or two items a frame.
    const r1 = warmupStep(state, s, ops, clock(5), 8);
    expect(calls.compile).toBe(1);
    expect(r1.total).toBe(6);
    expect(r1.done).toBeGreaterThan(0);
    expect(r1.done).toBeLessThan(6);
    let r = r1;
    for (let i = 0; i < 10 && !r.finished; i += 1) r = warmupStep(state, s, ops, clock(5), 8);
    expect(r).toMatchObject({ done: 6, total: 6, finished: true });
    expect(calls.textures).toEqual(textures);
    expect(calls.finished).toBe(3);
    // The scene's programs are built once for the materials found together.
    expect(calls.compile).toBe(1);
  });

  it('waits for programs the driver is still compiling, without blocking on them', () => {
    const s = scene([new MeshStandardMaterial()]);
    const { ops, calls } = fakeOps(2);
    const state = createWarmup();
    warmupStep(state, s, ops, clock(1));
    expect(calls.finished).toBe(0);
    warmupStep(state, s, ops, clock(1));
    expect(calls.finished).toBe(0);
    warmupStep(state, s, ops, clock(1));
    expect(calls.finished).toBe(1);
  });

  it('ends only after quiet steps, and takes in what mounts meanwhile', () => {
    const s = scene([new MeshStandardMaterial()]);
    const { ops, calls } = fakeOps();
    const state = createWarmup();
    warmupStep(state, s, ops, clock(1));
    // A figure mounts a frame later (its file loaded): its material and texture join in.
    s.add(
      new Mesh(
        undefined,
        new MeshStandardMaterial({ map: new CanvasTexture(document.createElement('canvas')) }),
      ),
    );
    let r = warmupStep(state, s, ops, clock(1));
    expect(r.finished).toBe(false);
    for (let i = 0; i < WARMUP_QUIET_STEPS; i += 1) r = warmupStep(state, s, ops, clock(1));
    expect(r.finished).toBe(true);
    expect(calls.compile).toBe(2);
    expect(r.done).toBe(3);
  });
});
