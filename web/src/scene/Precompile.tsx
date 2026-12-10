/**
 * Compiles every material in the scene up front: hidden layers and absent
 * people included (three.js compile walks the whole graph, visible or not).
 * The scene keeps everything mounted and only toggles visibility, so after
 * this a layer toggle, a camera change or someone walking in never compiles
 * a shader mid-playback (a visible hitch, worst on laptop GPUs).
 *
 * three.js keys a program on the render target it draws into: drawing to
 * the canvas bakes the sRGB output transfer into the shader, drawing into a
 * render target keeps it linear. The scene is always drawn by the
 * post-processing composer into its linear input buffer, so compiling with
 * the canvas bound would build programs that are never used. Compilation
 * therefore runs with a linear scratch target bound, exactly as the
 * composer's render pass will draw.
 *
 * It runs once the content has mounted and again whenever objects are added
 * later (e.g. a live feed's newcomer), checked every CHECK_EVERY frames.
 * compileAsync uses KHR_parallel_shader_compile where the driver has it; the
 * programs themselves are created synchronously inside the call.
 */
import { useFrame, useThree } from '@react-three/fiber';
import { useEffect, useMemo, useRef } from 'react';
import { HalfFloatType, WebGLRenderTarget } from 'three';

const CHECK_EVERY = 30;

export function Precompile() {
  const gl = useThree((s) => s.gl);
  const scene = useThree((s) => s.scene);
  const camera = useThree((s) => s.camera);
  // Same kind of target as the composer's input buffer: linear colour, half float.
  const linearTarget = useMemo(() => new WebGLRenderTarget(1, 1, { type: HalfFloatType }), []);
  useEffect(() => () => linearTarget.dispose(), [linearTarget]);
  const frames = useRef(0);
  const compiledCount = useRef(-1);
  const busy = useRef(false);
  useFrame(() => {
    frames.current += 1;
    if (busy.current || (compiledCount.current >= 0 && frames.current % CHECK_EVERY !== 0)) return;
    let objects = 0;
    scene.traverse(() => {
      objects += 1;
    });
    if (objects === compiledCount.current) return;
    compiledCount.current = objects;
    busy.current = true;
    const previous = gl.getRenderTarget();
    gl.setRenderTarget(linearTarget);
    const done = gl.compileAsync(scene, camera);
    gl.setRenderTarget(previous);
    done
      .catch(() => {
        // A failed precompile only means shaders compile on first draw instead.
      })
      .finally(() => {
        busy.current = false;
      });
  });
  return null;
}
