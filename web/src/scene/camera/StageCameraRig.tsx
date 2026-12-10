/**
 * The stage kit's camera rig for every 3D page that is not the twin's
 * apartment (that one is IsoCameraRig, which adds the sensor and
 * robot-follow presets on the same maths). One persistent perspective
 * camera for the page, an orbit, and a glide toward a framing goal.
 *
 *  - `frame`: world points the shot must contain (a robot's bounding box, a
 *    care home's footprint, a radar scene);
 *  - `focus`: when set (an open alarm, a selected part), the rig glides to
 *    frame those points instead and glides back when it clears;
 *  - `scale`: building / apartment / object / macro (stageFraming.STAGE_SCALES):
 *    lens, margin and dolly limits; the elevation and the easing are the
 *    same everywhere;
 *  - `insets`: screen pixels covered by panels. The projection is shifted
 *    so the subject centres in the free area, and the fit uses only that
 *    area, so panels never cover the subject. Default: the insets the
 *    page's StageLayout measures (stageInsets.useStageInsets).
 *
 * Performance: the goal is recomputed only when its inputs change; the
 * per-frame glide reuses preallocated vectors and stops once it arrives;
 * the user's orbit cancels the glide until the goal changes again.
 */
import { OrbitControls, PerspectiveCamera } from '@react-three/drei';
import { useFrame, useThree } from '@react-three/fiber';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Vector3, type PerspectiveCamera as PerspCam } from 'three';
import type { OrbitControls as OrbitControlsImpl } from 'three-stdlib';
import { damp } from '@/lib/math';
import type { Vec3 } from '@/lib/vec';
import { useRenderWhile } from '@/scene/frame/useRenderWhile';
import { cameraPosition, centerOf } from './cameraMath';
import type { ScreenInsets } from './insets';
import {
  insetShift,
  STAGE_AZIMUTH,
  STAGE_ELEVATION,
  STAGE_GLIDE_RATE,
  STAGE_SCALES,
  stageGoal,
  stageOrbitLimits,
  type StageScale,
} from './stageFraming';
import { useStageInsets } from './stageInsets';

export interface StageCameraRigProps {
  /** World points the default shot contains. Keep the array stable (useMemo): a new array is a new goal. */
  frame: readonly Vec3[];
  /** World points to frame instead while set (an event, a selection); stable like `frame`. */
  focus?: readonly Vec3[] | null;
  scale: StageScale;
  /** Viewing azimuth, radians (cameraMath convention); default the south-east diagonal. */
  azimuth?: number;
  /** Panel cover in pixels; default the measured insets of the page's StageLayout. */
  insets?: ScreenInsets;
  interactive?: boolean;
  autoOrbit?: boolean;
  /** Changing it re-runs the glide to the current goal (a "reset view" button). */
  nonce?: number;
}

export function StageCameraRig({
  frame,
  focus = null,
  scale,
  azimuth = STAGE_AZIMUTH,
  insets,
  interactive = true,
  autoOrbit = false,
  nonce = 0,
}: StageCameraRigProps) {
  const camera = useRef<PerspCam | null>(null);
  const [persp, setPersp] = useState<PerspCam | null>(null);
  const bindCamera = useCallback((cam: PerspCam | null) => {
    camera.current = cam;
    setPersp(cam);
  }, []);
  const controls = useRef<OrbitControlsImpl>(null);
  const size = useThree((s) => s.size);
  const spec = STAGE_SCALES[scale];
  const measured = useStageInsets();
  const { top = 0, right = 0, bottom = 0, left = 0 } = insets ?? measured ?? {};

  const goal = useMemo(
    () =>
      stageGoal(
        focus && focus.length > 0 ? focus : frame,
        scale,
        size.width,
        size.height,
        { top, right, bottom, left },
        azimuth,
      ),
    [focus, frame, scale, size.width, size.height, top, right, bottom, left, azimuth],
  );
  const limits = useMemo(() => stageOrbitLimits(scale, size.height), [scale, size.height]);
  // The start pose matters only for the first mount; later goals glide from wherever it is.
  const [start] = useState(() =>
    cameraPosition(centerOf(frame), azimuth, STAGE_ELEVATION, goal.distance),
  );

  // On an on-demand canvas the rig asks for frames while it glides or orbits on its own.
  const invalidate = useThree((s) => s.invalidate);
  useRenderWhile(autoOrbit && !focus);
  const gliding = useRef(true);
  useEffect(() => {
    gliding.current = true;
    invalidate();
  }, [goal, nonce, invalidate]);

  // Insets contract: shift the projection so the target centres in the free area.
  useEffect(() => {
    const cam = camera.current;
    if (!cam) return undefined;
    const shift = insetShift({ top, right, bottom, left });
    cam.setViewOffset(size.width, size.height, shift.x, shift.y, size.width, size.height);
    return () => cam.clearViewOffset();
  }, [persp, size.width, size.height, top, right, bottom, left]);

  const goalTarget = useMemo(() => new Vector3(), []);
  const goalOffset = useMemo(() => new Vector3(), []);
  const offset = useMemo(() => new Vector3(), []);

  useFrame((state, dt) => {
    const cam = camera.current;
    const ctl = controls.current;
    if (!cam || !ctl || !gliding.current) return;
    state.invalidate();
    const k = 1 - Math.exp(-STAGE_GLIDE_RATE * dt);
    goalTarget.set(goal.target[0], goal.target[1], goal.target[2]);
    goalOffset.set(goal.offset[0], goal.offset[1], goal.offset[2]);
    offset.copy(cam.position).sub(ctl.target);
    ctl.target.set(
      damp(ctl.target.x, goalTarget.x, STAGE_GLIDE_RATE, dt),
      damp(ctl.target.y, goalTarget.y, STAGE_GLIDE_RATE, dt),
      damp(ctl.target.z, goalTarget.z, STAGE_GLIDE_RATE, dt),
    );
    offset.lerp(goalOffset, k);
    cam.position.copy(ctl.target).add(offset);
    cam.fov = damp(cam.fov, goal.fovDeg, STAGE_GLIDE_RATE, dt);
    cam.near = goal.near;
    cam.far = goal.far;
    cam.updateProjectionMatrix();
    ctl.update();
    if (
      ctl.target.distanceTo(goalTarget) < 1e-3 * Math.max(1, goal.distance) &&
      offset.distanceTo(goalOffset) < 1e-3 * Math.max(1, goal.distance) &&
      Math.abs(cam.fov - goal.fovDeg) < 0.01
    ) {
      gliding.current = false;
    }
  });

  return (
    <>
      <PerspectiveCamera
        ref={bindCamera}
        makeDefault
        position={start}
        fov={spec.fovDeg}
        near={goal.near}
        far={goal.far}
      />
      <OrbitControls
        ref={controls}
        makeDefault
        camera={persp ?? undefined}
        enabled={interactive}
        enableDamping
        dampingFactor={0.08}
        enablePan={false}
        minPolarAngle={spec.minPolar}
        maxPolarAngle={spec.maxPolar}
        minDistance={limits.minDistance}
        maxDistance={limits.maxDistance}
        autoRotate={autoOrbit && !focus}
        autoRotateSpeed={spec.autoOrbitSpeed}
        onStart={() => {
          gliding.current = false;
        }}
      />
    </>
  );
}
