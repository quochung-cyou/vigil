/**
 * Attribution for tools/perf_probe.mjs --trace: which material a shader
 * compile belongs to, and which app code allocated GPU buffers. Pure, tested
 * in probeTrace.test.mjs. Stacks name source files only under the dev
 * server (`--dev`); in a production build they are minified.
 */

/** Frames of a stack inside the app's own source (`/src/…`), as "fn file:line". */
export function appFrames(stack, depth = 3) {
  const out = [];
  for (const raw of String(stack).split('\n')) {
    const line = raw.trim();
    if (!line.includes('/src/') || line.includes('/node_modules/')) continue;
    const m = /^at\s+(?:(.+?)\s+\()?.*?(\/src\/[^?:)]+)(?:\?[^:)]*)?:(\d+)(?::\d+)?\)?$/.exec(line);
    out.push(m ? `${m[1] ?? '<anonymous>'} ${m[2]}:${m[3]}` : line);
    if (out.length >= depth) break;
  }
  return out;
}

/** Count entries by `keyOf`, most frequent first, at most `limit` rows. */
export function topCounts(entries, keyOf, limit = 8) {
  const counts = new Map();
  for (const e of entries) {
    const k = keyOf(e);
    counts.set(k, (counts.get(k) ?? 0) + 1);
  }
  return [...counts.entries()]
    .map(([key, count]) => ({ key, count }))
    .sort((a, b) => b.count - a.count || a.key.localeCompare(b.key))
    .slice(0, limit);
}

/**
 * Library frames of a stack (no app frame, e.g. allocations inside the
 * render loop), as "fn package/file:line", skipping the probe's own wrappers.
 */
export function libraryFrames(stack, depth = 3) {
  const out = [];
  for (const raw of String(stack).split('\n')) {
    const line = raw.trim();
    if (!line.startsWith('at ') || line.includes('<anonymous>:')) continue;
    const m =
      /^at\s+(?:(.+?)\s+\()?.*?\/node_modules\/(?:\.vite\/deps\/)?([^?:)]+)(?:\?[^:)]*)?:(\d+)/.exec(
        line,
      );
    if (!m) continue;
    out.push(`${m[1] ?? '<anonymous>'} ${m[2]}:${m[3]}`);
    if (out.length >= depth) break;
  }
  return out;
}

/**
 * Top self-time functions of a DevTools CPU profile (`Profiler.stop`):
 * `{ key: "fn file:line", ms, share }`, most expensive first. `share` is the
 * fraction of all sampled time. Idle, program and GC nodes are kept (GC
 * is a real cost) except "(idle)", which is the main thread waiting.
 */
export function topSelfTime(profile, limit = 12, resolve = null) {
  const nodes = profile?.nodes ?? [];
  const samples = profile?.samples ?? [];
  const deltas = profile?.timeDeltas ?? [];
  const byId = new Map(nodes.map((n) => [n.id, n]));
  const selfUs = new Map();
  let totalUs = 0;
  for (let i = 0; i < samples.length; i += 1) {
    const node = byId.get(samples[i]);
    const dt = deltas[i + 1] ?? deltas[i] ?? 0;
    if (!node || node.callFrame.functionName === '(idle)') continue;
    const key = frameKey(node.callFrame, resolve);
    selfUs.set(key, (selfUs.get(key) ?? 0) + dt);
    totalUs += dt;
  }
  return [...selfUs.entries()]
    .map(([key, us]) => ({ key, ms: us / 1000, share: totalUs ? us / totalUs : 0 }))
    .sort((a, b) => b.ms - a.ms)
    .slice(0, limit);
}

/**
 * The part of a CPU profile sampled between `fromUs` and `toUs` (the
 * profile's own clock: `startTime` plus the summed `timeDeltas`, µs), e.g.
 * one long task. Same shape, so every summary here reads it.
 */
export function sliceProfile(profile, fromUs, toUs) {
  const samples = profile?.samples ?? [];
  const deltas = profile?.timeDeltas ?? [];
  const keep = { samples: [], timeDeltas: [] };
  let t = profile?.startTime ?? 0;
  let last = null;
  for (let i = 0; i < samples.length; i += 1) {
    t += deltas[i] ?? 0;
    if (t < fromUs || t > toUs) continue;
    keep.samples.push(samples[i]);
    keep.timeDeltas.push(last === null ? 0 : t - last);
    last = t;
  }
  // A sample's weight is the gap to the next one: the window's last sample keeps its own.
  if (keep.timeDeltas.length) keep.timeDeltas.push(0);
  return { ...profile, ...keep, startTime: fromUs, endTime: toUs };
}

/**
 * Sampled time charged to the nearest app frame on the stack (`isApp(key)`),
 * itself included: library and native work lands on the app function that
 * caused it ("(no app frame)" when none did, e.g. the renderer's own loop).
 * `{ key, ms, share }`, most expensive first; idle left out.
 */
export function nearestAppTime(profile, limit = 12, resolve = null, isApp = () => false) {
  const nodes = profile?.nodes ?? [];
  const samples = profile?.samples ?? [];
  const deltas = profile?.timeDeltas ?? [];
  const parent = new Map();
  for (const n of nodes) for (const c of n.children ?? []) parent.set(c, n.id);
  const byId = new Map(nodes.map((n) => [n.id, n]));
  const owner = new Map();
  const ownerOf = (id) => {
    if (owner.has(id)) return owner.get(id);
    const n = byId.get(id);
    const key = n ? frameKey(n.callFrame, resolve) : null;
    const up = parent.get(id);
    const own = key && isApp(key) ? key : up === undefined ? '(no app frame)' : ownerOf(up);
    owner.set(id, own);
    return own;
  };
  const totals = new Map();
  let totalUs = 0;
  for (let i = 0; i < samples.length; i += 1) {
    const node = byId.get(samples[i]);
    if (!node || node.callFrame.functionName === '(idle)') continue;
    const dt = deltas[i + 1] ?? deltas[i] ?? 0;
    totalUs += dt;
    const key = ownerOf(node.id);
    totals.set(key, (totals.get(key) ?? 0) + dt);
  }
  return [...totals.entries()]
    .map(([key, us]) => ({ key, ms: us / 1000, share: totalUs ? us / totalUs : 0 }))
    .sort((a, b) => b.ms - a.ms)
    .slice(0, limit);
}

/**
 * Who calls `name`: the sampled time under every frame named `name` (self and
 * callees), grouped by its call chain of `depth` callers ("a <- b <- c"),
 * most expensive first. For work no app frame owns (nearestAppTime's
 * "(no app frame)"): the library path that got there.
 */
export function callersOf(profile, name, { depth = 6, limit = 8, resolve = null } = {}) {
  const nodes = profile?.nodes ?? [];
  const samples = profile?.samples ?? [];
  const deltas = profile?.timeDeltas ?? [];
  const parent = new Map();
  for (const n of nodes) for (const c of n.children ?? []) parent.set(c, n.id);
  const byId = new Map(nodes.map((n) => [n.id, n]));
  const chainOf = new Map();
  const chain = (id) => {
    if (chainOf.has(id)) return chainOf.get(id);
    // The nearest frame named `name` at or above this node, then its callers.
    // Matched by the bundle's own name or, through `resolve`, the source's.
    const named = (f) =>
      f && (f.functionName === name || frameKey(f, resolve).startsWith(`${name} `));
    let at = id;
    while (at !== undefined && !named(byId.get(at)?.callFrame)) at = parent.get(at);
    let key = null;
    if (at !== undefined) {
      const parts = [];
      for (let up = at, k = 0; up !== undefined && k <= depth; up = parent.get(up), k += 1) {
        const f = byId.get(up)?.callFrame;
        if (!f || f.functionName === '(root)') break;
        parts.push(frameKey(f, resolve));
      }
      key = parts.join(' <- ');
    }
    chainOf.set(id, key);
    return key;
  };
  const totals = new Map();
  for (let i = 0; i < samples.length; i += 1) {
    const key = chain(samples[i]);
    if (!key) continue;
    totals.set(key, (totals.get(key) ?? 0) + (deltas[i + 1] ?? deltas[i] ?? 0));
  }
  return [...totals.entries()]
    .map(([key, us]) => ({ key, ms: us / 1000 }))
    .sort((a, b) => b.ms - a.ms)
    .slice(0, limit);
}

/**
 * WebGL entry points (native frames). On a software renderer (SwiftShader)
 * their self time is the GPU's work done on the CPU (compiles, uploads), so
 * the breakdown keeps it apart from the page's own JavaScript.
 */
const WEBGL_CALL =
  /^(get(Shader|Program)(InfoLog|Parameter)|getParameter|getError|getExtension|getContext|getSupportedExtensions|tex(Sub)?Image[23]D|texStorage[23]D|compressedTex(Sub)?Image[23]D|generateMipmap|buffer(Sub)?Data|compileShader|linkProgram|shaderSource|attachShader|create(Shader|Program|Texture|Buffer|Framebuffer|Renderbuffer|VertexArray)|draw(Arrays|Elements)(Instanced)?|drawBuffers|readPixels|clear|bindFramebuffer|framebufferTexture2D|renderbufferStorage(Multisample)?|blitFramebuffer|uniform\w+|vertexAttrib\w+|useProgram|bindTexture|bindBuffer|bindVertexArray|viewport|scissor|activeTexture|pixelStorei|enable|disable|blendFunc\w*|depthFunc|colorMask|depthMask|flush|finish|fenceSync|clientWaitSync|getSyncParameter|deleteSync)$/;

/**
 * Where the sampled main-thread time went, by kind: `webgl` (native WebGL
 * calls), `gc`, `json` (JSON.parse and stringify), `app` (the site's own
 * sources), `library` (node_modules), `program` (V8's own work: compiling,
 * the runtime), `native` (other built-ins, e.g. DecompressionStream, digest).
 * Values in ms; idle left out.
 */
export function selfTimeBreakdown(profile, resolve = null) {
  const nodes = profile?.nodes ?? [];
  const samples = profile?.samples ?? [];
  const deltas = profile?.timeDeltas ?? [];
  const kindOf = new Map();
  for (const n of nodes) {
    const f = n.callFrame;
    const name = f.functionName;
    let kind;
    if (name === '(idle)') kind = null;
    else if (name === '(garbage collector)') kind = 'gc';
    else if (name === '(program)' || name === '(root)') kind = 'program';
    else if (!f.url)
      kind = WEBGL_CALL.test(name) ? 'webgl' : /^(parse|stringify)$/.test(name) ? 'json' : 'native';
    else {
      const key = frameKey(f, resolve);
      kind = key.includes(' src/') ? 'app' : 'library';
    }
    kindOf.set(n.id, kind);
  }
  const out = { webgl: 0, gc: 0, json: 0, app: 0, library: 0, program: 0, native: 0 };
  for (let i = 0; i < samples.length; i += 1) {
    const kind = kindOf.get(samples[i]);
    if (!kind) continue;
    out[kind] += (deltas[i + 1] ?? deltas[i] ?? 0) / 1000;
  }
  return out;
}

/**
 * "fn file:line" of a CPU-profile call frame. `resolve(callFrame)` may map a
 * built bundle's position to its source (`{ name, source, line }`, see
 * probeSourceMap.mjs); the bundle's own name is kept when the map has none.
 */
export function frameKey(f, resolve = null) {
  const own = resolve?.(f);
  if (own) return `${own.name || f.functionName || '(anonymous)'} ${own.source}:${own.line}`;
  const file = String(f.url ?? '')
    .replace(/^.*\/(src|node_modules)\//, '$1/')
    .replace(/\?.*$/, '');
  return `${f.functionName || '(anonymous)'} ${file || '(native)'}:${(f.lineNumber ?? -1) + 1}`;
}

/**
 * Top inclusive-time functions of a CPU profile: the time each function was
 * on the stack (itself and everything it called), most expensive first,
 * `{ key, ms, share }` with `share` of all sampled time. `keep(key)` picks
 * which frames are listed (e.g. the app's own sources), so a parse step shows
 * as the app function that ran it, not only as the native JSON.parse.
 */
export function topTotalTime(profile, limit = 12, resolve = null, keep = () => true) {
  const nodes = profile?.nodes ?? [];
  const samples = profile?.samples ?? [];
  const deltas = profile?.timeDeltas ?? [];
  const byId = new Map(nodes.map((n) => [n.id, n]));
  const parent = new Map();
  for (const n of nodes) for (const c of n.children ?? []) parent.set(c, n.id);
  const keyOf = new Map(nodes.map((n) => [n.id, frameKey(n.callFrame, resolve)]));
  const totalUsBy = new Map();
  let totalUs = 0;
  for (let i = 0; i < samples.length; i += 1) {
    const node = byId.get(samples[i]);
    const dt = deltas[i + 1] ?? deltas[i] ?? 0;
    if (!node || node.callFrame.functionName === '(idle)') continue;
    totalUs += dt;
    const seen = new Set();
    for (let id = node.id; id !== undefined; id = parent.get(id)) {
      const key = keyOf.get(id);
      if (seen.has(key) || !keep(key)) continue;
      seen.add(key);
      totalUsBy.set(key, (totalUsBy.get(key) ?? 0) + dt);
    }
  }
  return [...totalUsBy.entries()]
    .map(([key, us]) => ({ key, ms: us / 1000, share: totalUs ? us / totalUs : 0 }))
    .sort((a, b) => b.ms - a.ms)
    .slice(0, limit);
}

/** Group key for a traced entry: its app frames, else its first library frames. */
export function stackKey(entry, depth = 3) {
  const frames = appFrames(entry.stack ?? '', depth);
  if (frames.length) return frames.join(' <- ');
  const lib = libraryFrames(entry.stack ?? '', depth);
  return lib.length ? `[lib] ${lib.join(' <- ')}` : '(no app frame)';
}
