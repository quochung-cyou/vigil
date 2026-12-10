/**
 * Which render loop a SceneCanvas runs (stage kit).
 *
 *  - 'always': a frame on every display refresh (the main stage of a page,
 *    where playback and the camera move all the time);
 *  - 'demand': a frame only when something invalidates the canvas: the
 *    camera moves, a prop changes, the canvas resizes, a label is placed, or
 *    useRenderWhile(true) while something animates. An idle canvas (a device
 *    model beside the panels) then costs nothing.
 *
 * Before its first frame a canvas warms its scene up (SceneWarmup: textures
 * uploaded and programs built a little per frame) with the loop held. Then
 * every canvas renders continuously until it is ready: SceneReady counts
 * rendered frames, and Precompile and the stage loader wait for it. Still
 * mode (captures) behaves like 'demand' once ready. The quality monitor runs
 * only on canvases that always render: sparse on-demand frames would read as
 * slow frames and step the whole page's quality down.
 */
export type CanvasFrameloop = 'always' | 'demand';

export interface CanvasLoop {
  /** 'never' while the scene's GPU warm-up runs (SceneWarmup): no frame before it is done. */
  frameloop: CanvasFrameloop | 'never';
  /** Whether the PerformanceMonitor may judge this canvas's frame rate. */
  monitor: boolean;
}

export function canvasLoop(
  frameloop: CanvasFrameloop,
  still: boolean,
  ready: boolean,
  warming = false,
): CanvasLoop {
  const idles = still || frameloop === 'demand';
  if (warming) return { frameloop: 'never', monitor: !idles };
  return { frameloop: idles && ready ? 'demand' : 'always', monitor: !idles };
}
