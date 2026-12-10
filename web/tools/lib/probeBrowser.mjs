/**
 * Launch Chromium for the probe with a chosen WebGL backend, and report
 * which renderer it actually got. GPU modes use the full Chromium build
 * (new headless), which can drive a real GPU without a display.
 */
import { homedir } from 'node:os';
import { join } from 'node:path';

const GPU_FLAGS = ['--enable-gpu', '--ignore-gpu-blocklist', '--enable-gpu-rasterization'];

export const GL_MODES = {
  'gpu-vulkan': {
    channel: 'chromium',
    args: [
      ...GPU_FLAGS,
      '--use-angle=vulkan',
      '--enable-features=Vulkan',
      '--disable-vulkan-surface',
    ],
  },
  'gpu-egl': { channel: 'chromium', args: [...GPU_FLAGS, '--use-gl=angle', '--use-angle=gl-egl'] },
  swiftshader: {
    args: ['--use-angle=swiftshader', '--enable-unsafe-swiftshader', '--ignore-gpu-blocklist'],
  },
};

/** Order tried by `--gl auto`. */
export const AUTO_ORDER = ['gpu-vulkan', 'gpu-egl', 'swiftshader'];

/**
 * Why `--gl <gl>` may not start here, or null. tools/gate.sh, verify_patch.sh and deploy_web.sh
 * export VIGIL_BROWSER_GL=swiftshader: their browsers stay off the shared GPU, where a WebGL
 * context beside the user's compute job is torn down (Xid 109). `auto` is refused there too, not
 * narrowed (tools/browsers/gl_guard.py checks their commands name the mode). `env` is the
 * environment read (the process's own unless given), so a test states the one it means.
 */
export function glRefusal(gl, env = process.env) {
  const required = env.VIGIL_BROWSER_GL;
  if (!required || gl === required) return null;
  return `--gl ${gl} refused: VIGIL_BROWSER_GL=${required} (set by the gate, verify and deploy scripts)`;
}

export function isSoftwareRenderer(renderer) {
  return !renderer || /swiftshader|llvmpipe|software|basic render/i.test(renderer);
}

async function chromium() {
  // A private install (tools/README: playwright install), not the shared ~/.cache, which other jobs clear.
  process.env.PLAYWRIGHT_BROWSERS_PATH ??= join(homedir(), 'tools', 'playwright-browsers');
  return (await import('playwright')).chromium;
}

/** The unmasked WebGL2 renderer string of a fresh page, or null without WebGL2. */
export async function rendererOf(browser) {
  const page = await browser.newPage();
  try {
    return await page.evaluate(() => {
      const gl = document.createElement('canvas').getContext('webgl2');
      if (!gl) return null;
      const ext = gl.getExtension('WEBGL_debug_renderer_info');
      return String(
        ext ? gl.getParameter(ext.UNMASKED_RENDERER_WEBGL) : gl.getParameter(gl.RENDERER),
      );
    });
  } finally {
    await page.close();
  }
}

/**
 * Launch one mode; returns `{ browser, mode, renderer }` (renderer null if WebGL2 failed).
 * `extraArgs` are added to the mode's flags (e.g. a fake camera for the onboarding walkthrough).
 */
export async function launchMode(mode, extraArgs = []) {
  const spec = GL_MODES[mode];
  if (!spec) throw new Error(`unknown --gl ${mode} (${Object.keys(GL_MODES).join(', ')}, auto)`);
  const refused = glRefusal(mode);
  if (refused) throw new Error(refused);
  const args = [...spec.args, ...extraArgs];
  const browser = await (await chromium()).launch({ channel: spec.channel, args });
  const renderer = await rendererOf(browser).catch(() => null);
  return { browser, mode, renderer };
}

/**
 * Console or page-error text of a WebGL context a GPU backend could not make or keep. On a
 * GPU shared with compute jobs the driver can kill Chrome's context mid-page (NVIDIA Xid 109,
 * context-switch timeout); Chrome then blocks WebGL for the origin, so every later page fails
 * too. The last pattern is CONTEXT_LOSS_PROBE's own line, for a context lost after it was made.
 */
const CONTEXT_FAILURES = [
  /A WebGL context could not be created/i,
  /Error creating WebGL context/i,
  /caused context loss and was blocked/i,
  /\[probe\] webglcontextlost/,
];

/** The first message that shows a WebGL context failure, or null. */
export function contextFailure(messages) {
  return messages.find((m) => CONTEXT_FAILURES.some((re) => re.test(m))) ?? null;
}

/**
 * Whether a page run under `--gl <gl>` on backend `mode` should run again in SwiftShader:
 * only for `auto` on a GPU backend whose context failed. A named mode is never second-guessed,
 * and SwiftShader's own failures are real page failures.
 */
export function fallBackFor(gl, mode, failure) {
  return gl === 'auto' && mode !== 'swiftshader' && failure !== null;
}

/** Init script: report a lost WebGL context in the console (the event does not bubble; a capture listener sees it). */
export const CONTEXT_LOSS_PROBE =
  "addEventListener('webglcontextlost', () => console.warn('[probe] webglcontextlost'), true);";

/**
 * A one-shot signal: raised when a page's GPU context fails under `auto`, so a tool stops
 * waiting on that page (its ready selector, its settle time) and runs it again at once.
 */
export function lossSignal() {
  let raised = false;
  let waiters = [];
  return {
    get raised() {
      return raised;
    },
    raise() {
      if (raised) return;
      raised = true;
      for (const w of waiters) w(true);
      waiters = [];
    },
    reset() {
      raised = false;
      waiters = [];
    },
    /**
     * `work` or the signal, whichever comes first: resolves true when the signal won, false when
     * `work` finished. A rejection of `work` is passed on, unless the signal won first (then the
     * abandoned `work`, e.g. a wait on a page about to close, may reject unobserved).
     */
    race(work) {
      const done = work.then(() => false);
      done.catch(() => {});
      if (raised) return Promise.resolve(true);
      return Promise.race([done, new Promise((resolve) => waiters.push(resolve))]);
    },
  };
}

/**
 * A browser for a tool's pages under `--gl <gl>`. Pages come from `newPage`, which watches them
 * for a WebGL context failure. A tool wraps its waits on a page in `orLost(work)`, which returns
 * true as soon as the GPU context of an `auto` run fails (no waiting out the ready timeout).
 * After each page (or flow) the tool asks `rerun(what)`: under `auto`, a GPU context failure
 * closes the GPU browser, relaunches in SwiftShader, logs why and returns true (once; the
 * session stays in SwiftShader), so the tool runs that page again instead of reporting a page
 * failure the GPU caused.
 */
export async function openSession(gl, extraArgs = [], log = (line) => console.warn(line)) {
  let current = await launchBrowser(gl, extraArgs);
  let failure = null;
  const lost = lossSignal();
  const note = (text) => {
    failure ??= contextFailure([text]);
    if (fallBackFor(gl, current.mode, failure)) lost.raise();
  };
  const watch = (page) => {
    page.on('console', (m) => note(m.text()));
    page.on('pageerror', (e) => note(String(e?.message ?? e)));
  };
  return {
    get browser() {
      return current.browser;
    },
    get mode() {
      return current.mode;
    },
    get renderer() {
      return current.renderer;
    },
    async newPage(options) {
      const page = await current.browser.newPage(options);
      await page.addInitScript(CONTEXT_LOSS_PROBE);
      watch(page);
      return page;
    },
    /** `work` (a wait on the page), or the moment this run's GPU context fails: true when it failed. */
    orLost(work) {
      return lost.race(work);
    },
    async rerun(what) {
      const seen = failure;
      failure = null;
      lost.reset();
      if (!fallBackFor(gl, current.mode, seen)) return false;
      log(`${what}: ${current.mode} lost its WebGL context ("${seen}"); --gl auto runs it again, and the rest, in swiftshader`);
      await current.browser.close();
      current = await launchMode('swiftshader', extraArgs);
      return true;
    },
    close() {
      return current.browser.close();
    },
  };
}

/**
 * `auto`: the first GPU mode that yields a hardware renderer, else SwiftShader.
 * A named mode is used as is (and reported, even if it fell back to software).
 */
export async function launchBrowser(gl, extraArgs = []) {
  const refused = glRefusal(gl);
  if (refused) throw new Error(refused);
  if (gl !== 'auto') return launchMode(gl, extraArgs);
  const reasons = [];
  for (const mode of AUTO_ORDER) {
    const r = await launchMode(mode, extraArgs).catch((e) => {
      reasons.push(`${mode}: ${String(e?.message ?? e).split('\n')[0]}`);
      return null;
    });
    if (!r) continue;
    if (mode === 'swiftshader' || !isSoftwareRenderer(r.renderer)) return r;
    await r.browser.close();
  }
  throw new Error(`no WebGL2 backend could be started (${reasons.join('; ')})`);
}
