import { useState, type KeyboardEvent, type PointerEvent } from 'react';
import { nearestIndex, type ChartPoint } from './linePath';
import type { LinearScale } from './scale';

/**
 * Crosshair state for a line chart: the pointer snaps to the nearest data x
 * of the anchor series; arrow keys step through the same points.
 */
export function useCrosshair(anchor: readonly ChartPoint[], x: LinearScale, plotLeft: number) {
  const [index, setIndex] = useState<number | null>(null);
  const clampIndex = (i: number) => Math.max(0, Math.min(anchor.length - 1, i));

  const onPointerMove = (event: PointerEvent<SVGElement>) => {
    if (anchor.length === 0) return;
    const box = event.currentTarget.getBoundingClientRect();
    const value = x.invert(event.clientX - box.left + plotLeft);
    setIndex(nearestIndex(anchor, value));
  };

  const onKeyDown = (event: KeyboardEvent<SVGElement>) => {
    if (anchor.length === 0) return;
    const steps: Record<string, number> = {
      ArrowRight: 1,
      ArrowLeft: -1,
      PageUp: 10,
      PageDown: -10,
    };
    if (event.key === 'Escape') {
      setIndex(null);
      return;
    }
    if (event.key === 'Home' || event.key === 'End') {
      event.preventDefault();
      setIndex(event.key === 'Home' ? 0 : anchor.length - 1);
      return;
    }
    const step = steps[event.key];
    if (step === undefined) return;
    event.preventDefault();
    setIndex((i) => clampIndex((i ?? (step > 0 ? -1 : anchor.length)) + step));
  };

  return {
    index: index !== null && index < anchor.length ? index : null,
    onPointerMove,
    onPointerLeave: () => setIndex(null),
    onKeyDown,
    onBlur: () => setIndex(null),
  };
}
