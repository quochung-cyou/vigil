/**
 * Runs the scene's GPU warm-up (warmup.ts) before its first rendered frame:
 * the canvas's render loop is held (SceneCanvas passes frameloop "never")
 * while this uploads textures and finishes programs a little per animation
 * frame, reporting real counts for the stage loader, then hands over.
 */
import { useThree } from '@react-three/fiber';
import { useEffect } from 'react';
import { HalfFloatType, WebGLRenderTarget, type Material } from 'three';
import type { StoreApi } from 'zustand';
import type { StageSteps } from '@/ui/StageLoader';
import { createWarmup, warmupStep, type WarmupOps } from './warmup';

/** The warm-up's counts, for the stage loader (its StageSteps). */
export type WarmupProgress = StageSteps;

interface ProgramLike {
  isReady(): boolean;
  getUniforms(): unknown;
}

export function SceneWarmup({
  progress,
  onDone,
}: {
  progress: StoreApi<WarmupProgress>;
  onDone: () => void;
}) {
  const gl = useThree((s) => s.gl);
  const scene = useThree((s) => s.scene);
  const camera = useThree((s) => s.camera);
  useEffect(() => {
    const state = createWarmup();
    // Programs are keyed on the target they draw into: compile as the composer draws, into a
    // linear half-float buffer (as Precompile does), not for the canvas.
    const linearTarget = new WebGLRenderTarget(1, 1, { type: HalfFloatType });
    const ops: WarmupOps = {
      compileScene: () => {
        const previous = gl.getRenderTarget();
        gl.setRenderTarget(linearTarget);
        gl.compile(scene, camera);
        gl.setRenderTarget(previous);
      },
      initTexture: (t) => gl.initTexture(t),
      programsOf: (m: Material) => {
        const programs = (gl.properties.get(m) as { programs?: Map<string, ProgramLike> }).programs;
        return [...(programs?.values() ?? [])].map((p) => ({
          id: p,
          ready: () => p.isReady(),
          // The first use reads the link status: done here, not inside the first frame.
          finish: () => void p.getUniforms(),
        }));
      },
    };
    let frame = 0;
    const step = () => {
      const r = warmupStep(state, scene, ops, () => performance.now());
      progress.setState({ done: r.done, total: r.total });
      if (r.finished) onDone();
      else frame = requestAnimationFrame(step);
    };
    frame = requestAnimationFrame(step);
    return () => {
      cancelAnimationFrame(frame);
      linearTarget.dispose();
    };
  }, [gl, scene, camera, progress, onDone]);
  return null;
}
