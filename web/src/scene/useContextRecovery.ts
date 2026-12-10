/**
 * Recovery from a lost WebGL context (GPU reset, driver update, memory
 * pressure, a laptop switching GPUs). Nothing may touch a lost context:
 * React re-rendering the scene would call into it (post-processing reads
 * its attributes and throws), and one-shot renders such as the environment
 * map would come back black even if the browser restored it. So on loss the
 * canvas is unmounted at once, and after RESTORE_DELAY_MS a fresh canvas
 * (a new context, everything initialised as at start) takes its place.
 */
import { useCallback, useEffect, useState } from 'react';
import type { WebGLRenderer } from 'three';

/** Pause before mounting the fresh canvas, giving the GPU time to come back [D]. */
export const RESTORE_DELAY_MS = 750;

export interface ContextRecovery {
  /** Key for the canvas: bumped for every fresh canvas. */
  generation: number;
  /** The context is lost and the fresh canvas not mounted yet. */
  lost: boolean;
  /** Pass the renderer of each new canvas (onCreated). */
  watch: (gl: WebGLRenderer) => void;
}

export function useContextRecovery(): ContextRecovery {
  const [generation, setGeneration] = useState(0);
  const [lost, setLost] = useState(false);
  const [gl, setGl] = useState<WebGLRenderer | null>(null);
  const watch = useCallback((renderer: WebGLRenderer) => setGl(renderer), []);

  useEffect(() => {
    const el = gl?.domElement;
    if (!el) return;
    const onLost = () => setLost(true);
    el.addEventListener('webglcontextlost', onLost);
    return () => el.removeEventListener('webglcontextlost', onLost);
  }, [gl]);

  useEffect(() => {
    if (!lost) return;
    const id = window.setTimeout(() => {
      setGl(null);
      setGeneration((g) => g + 1);
      setLost(false);
    }, RESTORE_DELAY_MS);
    return () => window.clearTimeout(id);
  }, [lost]);

  return { generation, lost, watch };
}
