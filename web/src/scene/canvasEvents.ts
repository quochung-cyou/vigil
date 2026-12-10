/**
 * Pointer events for the shared canvas. React Three Fiber connects them to
 * the canvas's container in the first commit of its own root, which lands
 * after React has mounted the canvas — and possibly after React has already
 * removed it again (a canvas whose context is lost at once is unmounted by
 * useContextRecovery; a page that swaps its view mounts and drops one in the
 * same burst). The container is then gone and R3F would call
 * addEventListener on null, an uncaught error on the page. That root is
 * being torn down, so there is nothing to connect: the connect is skipped.
 */
import { events as pointerEvents } from '@react-three/fiber';

export const canvasEvents: typeof pointerEvents = (store) => {
  const e = pointerEvents(store);
  const connect = e.connect;
  return {
    ...e,
    connect: (target: HTMLElement | null) => {
      if (target && connect) connect(target);
    },
  };
};
