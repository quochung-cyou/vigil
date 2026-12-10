import { useFrame } from '@react-three/fiber';
import { useRef, type MutableRefObject } from 'react';
import { damp } from '@/lib/math';

/**
 * A ref that eases toward `target` every frame (rate in 1/s), starting from
 * `initial` (default: the first target). Read it inside useFrame.
 */
export function useDampedValue(
  target: number,
  rate = 4,
  initial?: number,
): MutableRefObject<number> {
  const value = useRef(initial ?? target);
  useFrame((_, dt) => {
    value.current = damp(value.current, target, rate, Math.min(dt, 0.1));
  });
  return value;
}
