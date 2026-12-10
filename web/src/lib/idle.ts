/**
 * Work that can wait until the page is idle (a viewer is not waiting for it):
 * one task per idle period, in the order queued, so a queue of builds never
 * becomes one long task. Uses requestIdleCallback where the browser has it
 * (MDN: Background Tasks API) with a deadline, so a page that is never idle
 * (a busy software renderer) still gets its work done; elsewhere (Safari) a
 * short timeout between tasks.
 */

/** Longest a queued task waits for an idle period, ms [D]. */
export const IDLE_TIMEOUT_MS = 1500;
/** Gap between tasks where requestIdleCallback is missing, ms [D]. */
export const FALLBACK_GAP_MS = 50;

type Task = () => void;

interface IdleHost {
  requestIdleCallback?: (cb: () => void, options?: { timeout: number }) => number;
  setTimeout: (cb: () => void, ms: number) => unknown;
}

/** A FIFO of idle-time tasks on `host` (the window; tests pass their own). */
export function createIdleQueue(host: IdleHost) {
  const queue: Task[] = [];
  let pending = false;
  const schedule = () => {
    if (pending || queue.length === 0) return;
    pending = true;
    const run = () => {
      pending = false;
      queue.shift()?.();
      schedule();
    };
    if (host.requestIdleCallback) host.requestIdleCallback(run, { timeout: IDLE_TIMEOUT_MS });
    else host.setTimeout(run, FALLBACK_GAP_MS);
  };
  /** Queue `task`; returns a function that takes it out again (if it has not run). */
  return function onIdle(task: Task): () => void {
    queue.push(task);
    schedule();
    return () => {
      const i = queue.indexOf(task);
      if (i >= 0) queue.splice(i, 1);
    };
  };
}

/** The page's idle queue (one for the app: tasks from every component take turns). */
export const onIdle = createIdleQueue(globalThis);
