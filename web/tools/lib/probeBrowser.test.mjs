import { describe, expect, it } from 'vitest';
import {
  CONTEXT_LOSS_PROBE,
  contextFailure,
  fallBackFor,
  glRefusal,
  lossSignal,
} from './probeBrowser.mjs';

// The console lines Chromium and three.js wrote when the shared H100's driver killed the
// gpu-vulkan context mid-page (NVIDIA Xid 109, 2026-11-12/13), and the probe's own line.
const LOST = [
  'THREE.WebGLRenderer: A WebGL context could not be created. Reason:  Web page caused context loss and was blocked',
  'THREE.WebGLRenderer: A WebGL context could not be created. Reason:  Could not create a WebGL context, VENDOR = 0x10de, DEVICE = 0x2330, Sandboxed = no, Optimus = no, AMD switchable = no, Reset notification strategy = 0x0000, ErrorMessage = BindToCurrentSequence failed: .',
  'Error: Error creating WebGL context.',
  '[probe] webglcontextlost',
];

describe('the --gl auto fallback to SwiftShader', () => {
  it('recognises a WebGL context the GPU could not make or keep', () => {
    for (const line of LOST) expect(contextFailure(['an unrelated warning', line])).toBe(line);
  });

  it('does not take other page errors for a lost context', () => {
    expect(contextFailure([])).toBeNull();
    expect(
      contextFailure([
        'THREE.WebGLRenderer: KHR_parallel_shader_compile extension not supported.',
        "TypeError: Cannot read properties of undefined (reading 'position')",
        'THREE.WebGLProgram: Shader Error 0 - VALIDATE_STATUS false',
      ]),
    ).toBeNull();
  });

  it('retries only under auto, only from a GPU backend, only after a context failure', () => {
    const lost = contextFailure(LOST);
    expect(fallBackFor('auto', 'gpu-vulkan', lost)).toBe(true);
    expect(fallBackFor('auto', 'gpu-egl', lost)).toBe(true);
    // SwiftShader's own failures are real page failures; a named mode is used as asked.
    expect(fallBackFor('auto', 'swiftshader', lost)).toBe(false);
    expect(fallBackFor('gpu-vulkan', 'gpu-vulkan', lost)).toBe(false);
    expect(fallBackFor('swiftshader', 'swiftshader', lost)).toBe(false);
    // A GPU page that kept its context is not run again.
    expect(fallBackFor('auto', 'gpu-vulkan', null)).toBe(false);
  });

  it('stops waiting on a page the moment its GPU context fails, not at the ready timeout', async () => {
    const lost = lossSignal();
    // The page is ready first: the wait finishes as before.
    expect(await lost.race(Promise.resolve('ready'))).toBe(false);
    // The context fails while the ready wait (here a 90 s timeout) is still running.
    let reject;
    const ready = new Promise((_, r) => {
      reject = r;
    });
    const t0 = Date.now();
    const raced = lost.race(ready);
    setTimeout(() => lost.raise(), 5);
    expect(await raced).toBe(true);
    expect(Date.now() - t0).toBeLessThan(1000);
    // The abandoned wait later rejects (its page closes): nothing is left unhandled.
    reject(new Error('page closed'));
    await new Promise((r) => setTimeout(r, 0));
    // Once raised, a new wait returns at once; a timeout of the wait still reaches the tool otherwise.
    expect(await lost.race(new Promise(() => {}))).toBe(true);
    lost.reset();
    await expect(lost.race(Promise.reject(new Error('Timeout 90000ms exceeded')))).rejects.toThrow('Timeout');
  });

  it('reports a context lost after it was made, in the line the decision reads', () => {
    expect(CONTEXT_LOSS_PROBE).toContain("'webglcontextlost'");
    expect(CONTEXT_LOSS_PROBE).toContain(LOST[3]);
    // A capture listener on the window: the event does not bubble from the canvas.
    expect(CONTEXT_LOSS_PROBE).toMatch(/, true\);$/);
  });
});

// Every case states its environment: the gate itself runs these tests with
// VIGIL_BROWSER_GL=swiftshader exported (tools/gate_env.sh), a shell by hand without it.
describe('VIGIL_BROWSER_GL (the gate, verify and deploy scripts set it to swiftshader)', () => {
  const gate = { VIGIL_BROWSER_GL: 'swiftshader' };

  it('refuses every other mode, auto included, and allows that one', () => {
    for (const gl of ['auto', 'gpu-vulkan', 'gpu-egl']) {
      expect(glRefusal(gl, gate)).toContain(`--gl ${gl} refused: VIGIL_BROWSER_GL=swiftshader`);
    }
    expect(glRefusal('swiftshader', gate)).toBeNull();
  });

  it('leaves a run without it to its --gl', () => {
    for (const gl of ['auto', 'gpu-vulkan', 'swiftshader']) {
      expect(glRefusal(gl, {})).toBeNull();
      expect(glRefusal(gl, { VIGIL_BROWSER_GL: '' })).toBeNull();
    }
  });

  it('allows only the mode it names, whichever that is', () => {
    const other = { VIGIL_BROWSER_GL: 'gpu-egl' };
    expect(glRefusal('gpu-egl', other)).toBeNull();
    expect(glRefusal('swiftshader', other)).toContain(
      '--gl swiftshader refused: VIGIL_BROWSER_GL=gpu-egl',
    );
  });

  it('reads the process environment when none is given', () => {
    expect(glRefusal('auto')).toBe(glRefusal('auto', process.env));
  });
});
