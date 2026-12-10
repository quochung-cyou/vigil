import { useEffect, useState } from 'react';

/**
 * True once `when` has been true for one painted frame: a page shows its
 * shell (titles, panels, the stage loader) before heavy work in the same
 * task, e.g. mounting a 3D scene, which builds its geometry and uploads it in
 * one long first frame. A requestAnimationFrame callback runs before that
 * frame's paint; a task it queues runs after it (web.dev, "Optimize long
 * tasks": yield so the browser can paint).
 */
export function useAfterPaint(when: boolean): boolean {
  const [painted, setPainted] = useState(false);
  useEffect(() => {
    if (!when || painted) return undefined;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const frame = requestAnimationFrame(() => {
      timer = setTimeout(() => setPainted(true), 0);
    });
    return () => {
      cancelAnimationFrame(frame);
      if (timer !== undefined) clearTimeout(timer);
    };
  }, [when, painted]);
  return when && painted;
}
