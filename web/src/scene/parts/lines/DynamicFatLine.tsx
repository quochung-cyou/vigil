/**
 * A fat line whose points change every frame (a planned path, a live
 * trace) without re-rendering React or allocating: a fixed-capacity
 * segment buffer is created once and rewritten in place through the
 * handle, typically from useFrame. Solid lines only (no dash distances).
 */
import { forwardRef, useEffect, useImperativeHandle, useMemo } from 'react';
import type { InstancedInterleavedBuffer, InterleavedBufferAttribute } from 'three';
import { Line2, LineGeometry } from 'three-stdlib';
import { useLineMaterial, type LineStyle } from './lineMaterial';
import { writeSegments } from './linePositions';

export interface DynamicLineHandle {
  /** Draw the first `count` points of a flat scene-space xyz array (extra points are dropped). */
  set(points: ArrayLike<number>, count: number): void;
  /** Draw nothing. */
  clear(): void;
}

export interface DynamicFatLineProps extends Omit<LineStyle, 'dashed' | 'dashSize' | 'gapSize'> {
  /** Most points the line can hold. */
  capacity: number;
  renderOrder?: number;
}

export const DynamicFatLine = forwardRef<DynamicLineHandle, DynamicFatLineProps>(
  function DynamicFatLine({ capacity, renderOrder = 0, ...style }, ref) {
    const material = useLineMaterial(style);
    const { geometry, buffer } = useMemo(() => {
      const g = new LineGeometry();
      g.setPositions(new Float32Array(Math.max(2, capacity) * 3));
      const start = g.getAttribute('instanceStart') as InterleavedBufferAttribute;
      g.instanceCount = 0;
      return { geometry: g, buffer: start.data as InstancedInterleavedBuffer };
    }, [capacity]);
    useEffect(() => () => geometry.dispose(), [geometry]);
    const line = useMemo(() => {
      const l = new Line2(geometry, material);
      // The bounds change every frame; culling would use the stale ones.
      l.frustumCulled = false;
      l.visible = false;
      return l;
    }, [geometry, material]);
    useImperativeHandle(
      ref,
      () => ({
        set(points, count) {
          const n = writeSegments(buffer.array as Float32Array, points, count);
          geometry.instanceCount = n;
          line.visible = n > 0;
          if (n === 0) return;
          buffer.clearUpdateRanges();
          buffer.addUpdateRange(0, n * 6);
          buffer.needsUpdate = true;
        },
        clear() {
          geometry.instanceCount = 0;
          line.visible = false;
        },
      }),
      [buffer, geometry, line],
    );
    return <primitive object={line} renderOrder={renderOrder} />;
  },
);
