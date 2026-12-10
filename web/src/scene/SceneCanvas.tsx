/**
 * The shared WebGL canvas for every 3D page: clamped DPR, soft shadows,
 * the material library, the backdrop and the finishing pass. Pages supply
 * the camera rig and the content as children.
 *
 * Performance:
 *  - the render tier (scene/env/quality.ts) sets the pixel ratio and the
 *    post-processing chain; a PerformanceMonitor steps one tier down when
 *    frames are slow, never up (no oscillation), unless `?quality=` pins it;
 *  - before the first frame the scene warms up a little per frame
 *    (SceneWarmup: every texture uploaded, every program built and linked),
 *    with real counts in the stage loader, so no frame takes them all;
 *  - every material is compiled right after mount (Precompile), and scene
 *    code keeps objects mounted and toggles visibility, so playback never
 *    compiles a shader;
 *  - if the browser drops the WebGL context (GPU reset, memory pressure),
 *    the canvas is replaced by a fresh one (useContextRecovery); meanwhile a
 *    calm "restoring" state shows instead of a black or broken view;
 *  - until the scene is ready, the stage loader (ui/StageLoader) shows the
 *    real progress of the data it waits for, so a stage is never blank.
 * In still mode (captures) quality is held and the loop stops once ready.
 * A canvas that is mostly idle (a device model beside the panels) passes
 * frameloop="demand": it renders until ready, then only when invalidated
 * (scene/canvasLoop.ts, scene/frame/useRenderWhile.ts).
 */
import { PerformanceMonitor } from '@react-three/drei';
import { Canvas } from '@react-three/fiber';
import { useCallback, useState, type ReactNode } from 'react';
import { NoToneMapping, SRGBColorSpace } from 'three';
import { createStore } from 'zustand';
import { useViewStore } from '@/data/store/viewStore';
import { canvasEvents } from './canvasEvents';
import { canvasLoop, type CanvasFrameloop } from './canvasLoop';
import { Atmosphere, type AtmosphereProps } from './env/Atmosphere';
import { GpuTimer } from './env/GpuTimer';
import { PostFx, type PostFxProps } from './env/PostFx';
import { useNearViewport } from '@/ui/hooks/useNearViewport';
import { StageLoader } from '@/ui/StageLoader';
import { QUALITY_SETTINGS } from './env/quality';
import { MaterialsProvider } from './materials/MaterialsProvider';
import { Precompile } from './Precompile';
import { SceneReady } from './SceneReady';
import { SceneWarmup, type WarmupProgress } from './SceneWarmup';
import styles from './SceneCanvas.module.css';
import { useContextRecovery } from './useContextRecovery';

export interface SceneCanvasProps {
  children: ReactNode;
  /** Describes the scene for assistive technology. */
  label: string;
  shadows?: boolean;
  atmosphere?: AtmosphereProps;
  fx?: PostFxProps;
  className?: string;
  /** 'always' (default) for a page's main stage; 'demand' for a canvas that is mostly idle. */
  frameloop?: CanvasFrameloop;
  /**
   * Mount the canvas only once its stage nears the viewport (a view further down a scrolling
   * panel): until then no context, upload or frame, and nothing to wait for.
   */
  whenVisible?: boolean;
}

export function SceneCanvas({
  children,
  label,
  shadows = true,
  atmosphere,
  fx,
  className,
  frameloop = 'always',
  whenVisible = false,
}: SceneCanvasProps) {
  const [stageRef, near] = useNearViewport<HTMLDivElement>(whenVisible);
  const quality = useViewStore((s) => s.quality);
  const still = useViewStore((s) => s.still);
  const stepDownQuality = useViewStore((s) => s.stepDownQuality);
  const [ready, setReady] = useState(false);
  const recovery = useContextRecovery();
  // The GPU warm-up of each canvas (a fresh one after a lost context warms again). Its counts
  // live in their own store: only the loader re-renders per warm-up frame, never the scene.
  const [warmed, setWarmed] = useState<number | null>(null);
  const [warm] = useState(() => createStore<WarmupProgress>(() => ({ done: 0, total: 0 })));
  const warming = warmed !== recovery.generation;
  const onWarmDone = useCallback(() => setWarmed(recovery.generation), [recovery.generation]);
  const loop = canvasLoop(frameloop, still, ready, warming);
  return (
    <div
      ref={stageRef}
      className={[styles.wrap, className].filter(Boolean).join(' ')}
      role="img"
      aria-label={label}
      data-scene-ready={ready ? 'true' : undefined}
      data-quality={quality}
      data-context-lost={recovery.lost ? 'true' : undefined}
    >
      {recovery.lost || !near ? null : (
        <Canvas
          key={recovery.generation}
          events={canvasEvents}
          frameloop={loop.frameloop}
          dpr={[1, QUALITY_SETTINGS[quality].maxDpr]}
          shadows={shadows ? 'soft' : false}
          gl={{
            antialias: false,
            alpha: false,
            stencil: false,
            powerPreference: 'high-performance',
          }}
          onCreated={({ gl: renderer }) => {
            renderer.toneMapping = NoToneMapping;
            renderer.outputColorSpace = SRGBColorSpace;
            renderer.localClippingEnabled = true;
            recovery.watch(renderer);
          }}
        >
          {loop.monitor ? <PerformanceMonitor onDecline={() => void stepDownQuality()} /> : null}
          <MaterialsProvider>
            <Atmosphere {...atmosphere} />
            {children}
            <Precompile />
          </MaterialsProvider>
          <PostFx {...fx} />
          <GpuTimer />
          {warming ? <SceneWarmup progress={warm} onDone={onWarmDone} /> : null}
          <SceneReady onReady={() => setReady(true)} />
        </Canvas>
      )}
      {!ready && !recovery.lost && near ? <StageLoader warmup={warming ? warm : null} /> : null}
      {recovery.lost ? (
        <div className={styles.restoring} role="status">
          <span className={styles.spinner} aria-hidden />
          Restoring the 3D view
        </div>
      ) : null}
    </div>
  );
}
