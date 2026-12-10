/**
 * In-page instrumentation for tools/perf_probe.mjs, installed with
 * page.addInitScript before the app loads. Self-contained (Playwright
 * serialises the function), and it only observes: every wrapped call
 * forwards to the original.
 *
 * Records on window.__probe:
 *  - WebGL contexts created / lost / restored, and canvas size changes;
 *  - live and created GPU objects (texture, buffer, framebuffer,
 *    renderbuffer, program), shader compiles, draw calls, triangles and
 *    framebuffer binds (render passes);
 *  - requestAnimationFrame timestamps (frame pacing);
 *  - long tasks (> 50 ms on the main thread);
 *  - canvases added to / removed from the document (scene remounts);
 *  - React commits per renderer (react-dom, @react-three/fiber) through a
 *    minimal DevTools hook;
 *  - route entry (tools/lib/probeEntry.mjs): first paint and first
 *    contentful paint, the largest contentful paint, the first WebGL draw,
 *    and when the page and its scene first said they were ready
 *    (`data-page-ready`, `data-scene-ready`), plus in-app navigations
 *    (hash changes) so an entry can be timed from a click.
 * Times are ms since the probe was installed (`performance.now() - t0`).
 */
export function instrumentPage(options = {}) {
  const t0 = performance.now();
  const now = () => performance.now() - t0;
  const trace = Boolean(options.trace);
  const TRACE_CAP = 5000;
  const stack = () => (trace ? String(new Error().stack ?? '') : '');
  // Recording time shown by the playback scrubber (trace attribution), or null.
  const recTime = () => {
    if (!trace) return null;
    const el = document.querySelector('input[aria-label="Playback position"]');
    return el ? Number(el.value) : null;
  };
  const kinds = ['texture', 'buffer', 'framebuffer', 'renderbuffer', 'program'];
  const zero = () => Object.fromEntries(kinds.map((k) => [k, 0]));
  const probe = {
    contexts: { created: 0, lost: 0, restored: 0, lostAtMs: [], list: [], lostIndex: [] },
    live: zero(),
    created: zero(),
    compiles: 0,
    compileAtMs: [],
    /** Every shader compile: time, three.js SHADER_NAME, stack (trace mode). */
    compileLog: [],
    /** Texture, buffer, framebuffer and program creations with stacks (trace mode only). */
    allocLog: [],
    draws: 0,
    tris: 0,
    bufferBytes: 0,
    textureUploads: 0,
    texturePixels: 0,
    binds: 0,
    /** readPixels calls by the page (GPU stalls; 0 means a stall warning is the browser's own readback). */
    readPixels: 0,
    frames: [],
    resizes: [],
    longTasks: [],
    canvases: { added: 0, removed: 0, removedAtMs: [] },
    commits: {},
    entry: {
      paints: {},
      lcpMs: null,
      firstDrawMs: null,
      pageReadyMs: null,
      sceneReadyMs: null,
      /**
       * Entered: the page said it is ready, no loader is on screen (PageLoading and
       * StageLoader, the live status regions) and, if it holds a 3D scene, that scene is
       * ready. Checked every frame, so a page that shows its scene later is not entered
       * when its loading shell is.
       */
      readyMs: null,
      enteredSinceMs: null,
      navs: [],
    },
  };
  /** How long the entered state must hold before it counts, ms [D]. */
  const ENTERED_HOLD_MS = 1000;
  window.__probe = probe;
  window.__probeNow = now;
  /** The probe clock's zero on the page's own clock (ms after its navigation started). */
  window.__probeT0 = t0;

  // WebGL contexts and their canvases.
  const glCanvases = [];
  const seen = new WeakSet();
  const getContext = HTMLCanvasElement.prototype.getContext;
  HTMLCanvasElement.prototype.getContext = function patchedGetContext(type, attrs) {
    const ctx = getContext.call(this, type, attrs);
    if (ctx && /webgl/i.test(String(type)) && !seen.has(ctx)) {
      seen.add(ctx);
      const index = probe.contexts.created;
      probe.contexts.created += 1;
      probe.contexts.list.push({
        atMs: now(),
        size: [this.width, this.height],
        inDocument: this.isConnected,
        stack: String(new Error().stack ?? ''),
      });
      glCanvases.push({ el: this, w: this.width, h: this.height });
      this.addEventListener('webglcontextlost', () => {
        probe.contexts.lost += 1;
        probe.contexts.lostAtMs.push(now());
        probe.contexts.lostIndex.push(index);
      });
      this.addEventListener('webglcontextrestored', () => {
        probe.contexts.restored += 1;
      });
    }
    return ctx;
  };

  // GPU objects, shader compiles, draws, passes.
  const liveSet = new WeakSet();
  const wrapPair = (proto, create, remove, kind) => {
    const c = proto[create];
    const d = proto[remove];
    if (!c || !d) return;
    proto[create] = function wrappedCreate(...args) {
      const o = c.apply(this, args);
      if (o && !liveSet.has(o)) {
        liveSet.add(o);
        probe.live[kind] += 1;
        probe.created[kind] += 1;
        if (trace && kind !== 'renderbuffer' && probe.allocLog.length < TRACE_CAP) {
          probe.allocLog.push({ tMs: now(), kind, stack: stack(), rec: recTime() });
        }
      }
      return o;
    };
    proto[remove] = function wrappedDelete(o) {
      if (o && liveSet.has(o)) {
        liveSet.delete(o);
        probe.live[kind] -= 1;
      }
      return d.call(this, o);
    };
  };
  const TRIANGLES = 4;
  for (const Ctor of [window.WebGLRenderingContext, window.WebGL2RenderingContext]) {
    if (!Ctor) continue;
    const proto = Ctor.prototype;
    wrapPair(proto, 'createTexture', 'deleteTexture', 'texture');
    wrapPair(proto, 'createBuffer', 'deleteBuffer', 'buffer');
    wrapPair(proto, 'createFramebuffer', 'deleteFramebuffer', 'framebuffer');
    wrapPair(proto, 'createRenderbuffer', 'deleteRenderbuffer', 'renderbuffer');
    wrapPair(proto, 'createProgram', 'deleteProgram', 'program');
    const compile = proto.compileShader;
    proto.compileShader = function wrappedCompile(shader) {
      probe.compiles += 1;
      const tMs = now();
      probe.compileAtMs.push(tMs);
      if (probe.compileLog.length < TRACE_CAP) {
        const src = this.getShaderSource(shader) ?? '';
        const name = /#define SHADER_NAME (.+)/.exec(src)?.[1]?.trim() ?? '(unnamed)';
        const entry = { tMs, name, stack: stack(), rec: recTime() };
        if (trace)
          entry.defines = [...src.matchAll(/#define (\w+)/g)].map((m) => m[1]).slice(0, 40);
        probe.compileLog.push(entry);
      }
      return compile.call(this, shader);
    };
    const read = proto.readPixels;
    proto.readPixels = function wrappedReadPixels(...args) {
      probe.readPixels += 1;
      return read.apply(this, args);
    };
    // Bytes handed to vertex and index buffers (bufferData's size or data), uploads included.
    const bufferData = proto.bufferData;
    proto.bufferData = function wrappedBufferData(target, data, ...rest) {
      probe.bufferBytes += typeof data === 'number' ? data : (data?.byteLength ?? 0);
      return bufferData.call(this, target, data, ...rest);
    };
    // Texture uploads: calls and pixels written. The long forms name width and height
    // (texImage2D at 3-4, texSubImage2D at 4-5); the short ones take them from the source.
    const sized = { texImage2D: [3, 4, 9], texSubImage2D: [4, 5, 9] };
    for (const [name, [wi, hi, longForm]] of Object.entries(sized)) {
      const f = proto[name];
      if (!f) continue;
      proto[name] = function wrappedTexUpload(...args) {
        const src = args.at(-1);
        const px =
          args.length >= longForm
            ? args[wi] * args[hi]
            : src && typeof src === 'object' && 'width' in src
              ? src.width * src.height
              : 0;
        probe.textureUploads += 1;
        probe.texturePixels += Number.isFinite(px) ? px : 0;
        return f.apply(this, args);
      };
    }
    const bind = proto.bindFramebuffer;
    proto.bindFramebuffer = function wrappedBind(target, fb) {
      probe.binds += 1;
      return bind.call(this, target, fb);
    };
    const draw = (name, countIndex, instancesIndex) => {
      const f = proto[name];
      if (!f) return;
      proto[name] = function wrappedDraw(...args) {
        probe.draws += 1;
        if (probe.entry.firstDrawMs === null) probe.entry.firstDrawMs = now();
        if (args[0] === TRIANGLES) {
          const instances = instancesIndex >= 0 ? args[instancesIndex] : 1;
          probe.tris += (args[countIndex] / 3) * instances;
        }
        return f.apply(this, args);
      };
    };
    draw('drawArrays', 2, -1);
    draw('drawElements', 1, -1);
    draw('drawArraysInstanced', 2, 3);
    draw('drawElementsInstanced', 1, 4);
  }

  // Frame pacing and canvas resizes, sampled every animation frame.
  const onFrame = (ts) => {
    probe.frames.push(ts - t0);
    for (const c of glCanvases) {
      if (c.el.width !== c.w || c.el.height !== c.h) {
        probe.resizes.push({ tMs: now(), from: [c.w, c.h], to: [c.el.width, c.el.height] });
        c.w = c.el.width;
        c.h = c.el.height;
      }
    }
    const e = probe.entry;
    if (e.readyMs === null) {
      const loading = document.querySelector('[role="status"][aria-live="polite"]');
      const scene = document.querySelector('[data-quality]');
      const entered =
        (e.pageReadyMs !== null || e.sceneReadyMs !== null) &&
        !loading &&
        (!scene || scene.getAttribute('data-scene-ready') === 'true');
      // It must hold for ENTERED_HOLD_MS: a page passing through a ready-looking state
      // for a frame (a heading before its data arrives) is not entered yet.
      if (!entered) e.enteredSinceMs = null;
      else if (e.enteredSinceMs === null) e.enteredSinceMs = now();
      else if (now() - e.enteredSinceMs >= ENTERED_HOLD_MS) e.readyMs = e.enteredSinceMs;
    }
    requestAnimationFrame(onFrame);
  };
  requestAnimationFrame(onFrame);

  // Long tasks.
  try {
    new PerformanceObserver((list) => {
      for (const e of list.getEntries())
        probe.longTasks.push({ tMs: e.startTime - t0, ms: e.duration });
    }).observe({ type: 'longtask', buffered: true });
  } catch {
    // Not supported: long tasks stay empty.
  }

  // Route entry: paints, the largest contentful paint, readiness, in-app navigations.
  try {
    new PerformanceObserver((list) => {
      for (const e of list.getEntries()) probe.entry.paints[e.name] = e.startTime - t0;
    }).observe({ type: 'paint', buffered: true });
    new PerformanceObserver((list) => {
      for (const e of list.getEntries()) probe.entry.lcpMs = e.startTime - t0;
    }).observe({ type: 'largest-contentful-paint', buffered: true });
  } catch {
    // Not supported: paints stay empty.
  }
  const readyAttrs = { 'data-page-ready': 'pageReadyMs', 'data-scene-ready': 'sceneReadyMs' };
  const markReady = (el) => {
    for (const [attr, key] of Object.entries(readyAttrs)) {
      if (probe.entry[key] === null && el.getAttribute?.(attr) === 'true') probe.entry[key] = now();
    }
  };
  new MutationObserver((mutations) => {
    for (const m of mutations) {
      if (m.type === 'attributes') markReady(m.target);
      for (const n of m.addedNodes) {
        if (n.nodeType !== 1) continue;
        markReady(n);
        for (const attr of Object.keys(readyAttrs))
          for (const el of n.querySelectorAll(`[${attr}="true"]`)) markReady(el);
      }
    }
  }).observe(document, {
    subtree: true,
    childList: true,
    attributes: true,
    attributeFilter: Object.keys(readyAttrs),
  });
  window.addEventListener('hashchange', () =>
    probe.entry.navs.push({ tMs: now(), hash: location.hash }),
  );

  // Canvas mounts / unmounts.
  const countCanvases = (node) => {
    if (node.nodeType !== 1) return 0;
    return (node.nodeName === 'CANVAS' ? 1 : 0) + node.querySelectorAll('canvas').length;
  };
  new MutationObserver((mutations) => {
    for (const m of mutations) {
      for (const n of m.addedNodes) probe.canvases.added += countCanvases(n);
      for (const n of m.removedNodes) {
        const k = countCanvases(n);
        if (k > 0) {
          probe.canvases.removed += k;
          probe.canvases.removedAtMs.push(now());
        }
      }
    }
  }).observe(document, { childList: true, subtree: true });

  // React commits per renderer (react-dom and the react-three-fiber reconciler).
  const names = new Map();
  window.__REACT_DEVTOOLS_GLOBAL_HOOK__ = {
    renderers: new Map(),
    supportsFiber: true,
    isDisabled: false,
    inject(internals) {
      const id = names.size + 1;
      names.set(id, internals?.rendererPackageName ?? `renderer-${id}`);
      this.renderers.set(id, internals);
      return id;
    },
    onScheduleFiberRoot() {},
    onCommitFiberRoot(id) {
      const name = names.get(id) ?? `renderer-${id}`;
      probe.commits[name] = (probe.commits[name] ?? 0) + 1;
    },
    onCommitFiberUnmount() {},
    onPostCommitFiberRoot() {},
    checkDCE() {},
  };
}

/** A snapshot of the cumulative counters, taken in the page (`page.evaluate(snapshotProbe)`). */
export function snapshotProbe() {
  const p = window.__probe;
  return {
    tMs: window.__probeNow(),
    live: { ...p.live },
    created: { ...p.created },
    compiles: p.compiles,
    draws: p.draws,
    bufferBytes: p.bufferBytes,
    textureUploads: p.textureUploads,
    texturePixels: p.texturePixels,
    tris: p.tris,
    binds: p.binds,
    readPixels: p.readPixels,
    frames: p.frames.length,
    commits: { ...p.commits },
    canvasesRemoved: p.canvases.removed,
    resizes: p.resizes.length,
    contexts: { ...p.contexts, lostAtMs: [...p.contexts.lostAtMs] },
    heapMb: performance.memory ? performance.memory.usedJSHeapSize / 1048576 : null,
    quality: document.querySelector('[data-quality]')?.getAttribute('data-quality') ?? null,
  };
}

/** Everything recorded so far (end of run). */
export function dumpProbe() {
  const p = window.__probe;
  return {
    frames: p.frames,
    longTasks: p.longTasks,
    resizes: p.resizes,
    compileAtMs: p.compileAtMs,
    compileLog: p.compileLog,
    allocLog: p.allocLog,
    canvasRemovedAtMs: p.canvases.removedAtMs,
    contexts: p.contexts,
    entry: p.entry,
  };
}

/**
 * Re-arm the entry marks before an in-app navigation (`--from`): the next
 * page's readiness and first draw are its own, not the page it came from.
 */
export function rearmEntry() {
  const e = window.__probe.entry;
  e.firstDrawMs = null;
  e.pageReadyMs = null;
  e.sceneReadyMs = null;
  e.readyMs = null;
  e.enteredSinceMs = null;
  return window.__probeNow();
}
