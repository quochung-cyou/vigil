/**
 * Serve the production build (web/dist) with Vite's preview server, for the
 * headless tools. Build first (`npm run build`).
 *
 * Port 0 (the default) lets the OS pick a free port, so tools and gates that run
 * at the same time never collide; the returned `url` names the port actually bound.
 * Pass a fixed port only to reach the server by hand.
 */
import { access } from 'node:fs/promises';
import { join, resolve } from 'node:path';

/** The port a started Vite server is listening on (the OS's pick when asked for 0). */
export function boundPort(httpServer) {
  const address = httpServer?.address();
  if (!address || typeof address === 'string') throw new Error('the server is not listening on a TCP port');
  return address.port;
}

/**
 * Start the Vite dev server (unminified sources, so stacks name /src files;
 * React runs in development mode, so timings are pessimistic).
 */
export async function startDev(root, port = 0) {
  const vite = await import('vite');
  const server = await vite.createServer({
    root,
    server: { port, strictPort: true },
    logLevel: 'warn',
  });
  await server.listen();
  return { url: `http://localhost:${boundPort(server.httpServer)}/`, close: () => server.close() };
}

/**
 * Start `vite preview` for `root` on `port` (0: a free port), serving the build
 * in `outDir` (relative to `root`, or absolute: a private build no other tool
 * rebuilds underneath a running probe). Returns `{ url, port, close }`.
 *
 * `proxy` (Vite's `preview.proxy`) forwards paths to another server, e.g. the
 * API to a local `vigil_cloud serve`, so the site and its API share an origin
 * as in production.
 */
export async function startPreview(root, port = 0, outDir = 'dist', proxy = undefined) {
  const dir = resolve(root, outDir);
  try {
    await access(join(dir, 'index.html'));
  } catch {
    throw new Error(`no build at ${dir}: run \`npm run build\` (or vite build --outDir) first`);
  }
  const vite = await import('vite');
  const server = await vite.preview({
    root,
    build: { outDir: dir },
    preview: { port, strictPort: true, ...(proxy ? { proxy } : {}) },
    logLevel: 'warn',
  });
  const bound = boundPort(server.httpServer);
  return {
    url: `http://localhost:${bound}/`,
    port: bound,
    close: () => new Promise((done) => server.httpServer.close(() => done(undefined))),
  };
}
