/**
 * The twin's one camera: a perspective camera that stays r3f's default for
 * the whole session, so switching presets never swaps cameras (a swap
 * rebuilds the post-processing composer: new render targets and shader
 * compiles on every view change).
 *
 * Architectural presets (overview, bedside, robot-follow) use a long lens
 * (ISO_FOV_DEG) from the preferred azimuth, framed by distance
 * (cameraGoal.archGoal): the isometric look with a little depth. Choosing a
 * preset glides target, distance and field of view to it; the user can then
 * orbit freely. "robot-follow" keeps tracking the robot. "camera" flies the
 * same camera to the ceiling camera's own pose and field of view
 * (useSensorView), with orbit off; leaving it hands the orientation back to
 * the orbit without a jump. "sensor" flies to the same pose and then lets the
 * user orbit away from it (at the sensor's lens), to see where the sensor
 * could not look. The dolly limits are pixels per metre at the target for
 * the lens in use, re-evaluated every frame, so moving between the long
 * lens and the sensor's wide one never snaps the distance. Screen insets
 * (panels) shift the projection so the model centres in the free area.
 */
import { OrbitControls, PerspectiveCamera } from '@react-three/drei';
import { useFrame, useThree } from '@react-three/fiber';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Quaternion, Vector3, type PerspectiveCamera as PerspCam } from 'three';
import type { OrbitControls as OrbitControlsImpl } from 'three-stdlib';
import type { Layout } from '@/data/contract';
import type { CameraPreset } from '@/data/store/viewStore';
import type { Vec3 } from '@/lib/vec';
import { damp } from '@/lib/math';
import { toSceneVec } from '@/scene/coords';
import { useSceneFrame } from '@/scene/frame/sceneFrameContext';
import type { ScreenInsets } from './insets';
import {
  archGoal,
  clipPlanes,
  ORBIT_MAX_PX_PER_M,
  ORBIT_MIN_PX_PER_M,
  orbitLimits,
} from './cameraGoal';
import {
  boxCorners,
  cameraPosition,
  centerOf,
  focalPx,
  ISO_ELEVATION,
  ISO_FOV_DEG,
  preferredAzimuth,
  viewBasis,
} from './cameraMath';
import { FOLLOW_HALF_M, FOLLOW_HEIGHT_M, presetFrame } from './presetGoal';
import { canvasFovDeg } from './sensorView';
import { useSensorView } from './useSensorView';

export interface IsoCameraRigProps {
  layout: Layout;
  preset: CameraPreset;
  /** Changes re-trigger the glide even for the same preset. */
  nonce?: number;
  insets?: ScreenInsets;
  interactive?: boolean;
  autoOrbit?: boolean;
  /** World points to frame in the overview instead of the layout (e.g. include a ring around it). */
  framePoints?: readonly Vec3[];
}

const GLIDE_RATE = 3.2;
/** Free margin around framed points (fraction of the free area). */
const MARGIN = 0.1;
/** How far ahead the sensor looks if its axis misses the floor, metres (its look point for the glide). */
const RETURN_M = 3;
/** Clip planes at the ceiling camera's pose (a room seen from its corner). */
const SENSOR_CLIP = { near: 0.05, far: 60 };

export function IsoCameraRig({
  layout,
  preset,
  nonce = 0,
  insets,
  interactive = true,
  autoOrbit = false,
  framePoints,
}: IsoCameraRigProps) {
  const camera = useRef<PerspCam | null>(null);
  const [persp, setPersp] = useState<PerspCam | null>(null);
  const bindCamera = useCallback((c: PerspCam | null) => {
    camera.current = c;
    setPersp(c);
  }, []);
  const controls = useRef<OrbitControlsImpl>(null);
  const frame = useSceneFrame();
  const size = useThree((s) => s.size);
  const sensor = useSensorView();
  // Both presets fly to the sensor's pose; only 'camera' stays locked there.
  const sensorPose = (preset === 'camera' || preset === 'sensor') && sensor !== null;
  const sensorView = preset === 'camera' && sensor !== null;
  const azimuth = useMemo(() => preferredAzimuth(layout), [layout]);
  const basis = useMemo(() => viewBasis(azimuth, ISO_ELEVATION), [azimuth]);
  const { top = 0, right = 0, bottom = 0, left = 0 } = insets ?? {};
  const availW = Math.max(200, size.width - left - right);
  const availH = Math.max(200, size.height - top - bottom);
  const focal = focalPx(size.height, ISO_FOV_DEG);
  const limits = useMemo(() => orbitLimits(focal), [focal]);

  const gliding = useRef(true);
  const inSensor = useRef(false);
  useEffect(() => {
    gliding.current = true;
  }, [preset, nonce, size.width, size.height, top, right, bottom, left]);

  useEffect(() => {
    const cam = camera.current;
    if (!cam) return undefined;
    cam.setViewOffset(
      size.width,
      size.height,
      (right - left) / 2,
      (bottom - top) / 2,
      size.width,
      size.height,
    );
    return () => cam.clearViewOffset();
  }, [persp, size.width, size.height, top, right, bottom, left]);

  // Goals. Static presets frame fixed points; robot-follow frames a fixed-size box that
  // moves with the robot, so only its target changes per frame.
  const staticGoal = useMemo(() => {
    if (preset === 'robot-follow') return null;
    // 'camera' and 'sensor' frame like the overview until the sensor pose is known (and on the way back).
    const framed = preset === 'camera' || preset === 'sensor' ? 'overview' : preset;
    const points =
      framed === 'overview' && framePoints ? framePoints : presetFrame(layout, framed, null);
    return archGoal(points, basis, focal, availW, availH, MARGIN);
  }, [layout, preset, framePoints, basis, focal, availW, availH]);
  const followOffset = useMemo(
    () =>
      archGoal(
        boxCorners([0, 0], FOLLOW_HALF_M, FOLLOW_HEIGHT_M),
        basis,
        focal,
        availW,
        availH,
        MARGIN,
      ).offset,
    [basis, focal, availW, availH],
  );
  const sensorGoal = useMemo(() => {
    if (!sensor) return null;
    const position = new Vector3(...sensor.position);
    const quaternion = new Quaternion(...sensor.quaternion);
    // The point the sensor looks at: where its axis meets the floor. Looking at it from
    // the mount with world up reproduces the sensor's orientation exactly (sensorView.ts
    // builds the same right/up/back basis), so the glide can be look-at all the way.
    const axis = new Vector3(0, 0, -1).applyQuaternion(quaternion);
    const reach = axis.y < -1e-3 ? -position.y / axis.y : RETURN_M;
    return {
      position,
      quaternion,
      lookAt: position.clone().addScaledVector(axis, reach),
      fov: canvasFovDeg(sensor.vFovDeg, size.height, availH),
    };
  }, [sensor, size.height, availH]);

  const start = useMemo(
    () => cameraPosition(centerOf(presetFrame(layout, 'overview', null)), azimuth),
    [layout, azimuth],
  );
  const goalTarget = useMemo(() => new Vector3(), []);
  const goalOffset = useMemo(() => new Vector3(), []);
  const offset = useMemo(() => new Vector3(), []);

  useFrame((_, dt) => {
    const cam = camera.current;
    const ctl = controls.current;
    if (!cam || !ctl) return;
    const k = 1 - Math.exp(-GLIDE_RATE * dt);
    // Dolly limits for the lens in use (pixels per metre at the target, as orbitLimits).
    const lens = focalPx(size.height, cam.fov);
    ctl.minDistance = lens / ORBIT_MAX_PX_PER_M;
    ctl.maxDistance = lens / ORBIT_MIN_PX_PER_M;

    if (sensorPose && sensorGoal) {
      if (preset === 'sensor' && !gliding.current) {
        // Arrived (or the user took over): orbit freely from the sensor's own view and lens.
        inSensor.current = false;
        return;
      }
      inSensor.current = true;
      if (!gliding.current) return;
      // Position and look point glide together and the camera always looks at the point,
      // so the room stays in view the whole way (slerping the orientation on its own
      // would point the narrow lens past the apartment mid-flight: a dark frame).
      // OrbitControls is disabled here; its target doubles as the look point, which keeps
      // the return to orbiting continuous.
      cam.position.lerp(sensorGoal.position, k);
      ctl.target.lerp(sensorGoal.lookAt, k);
      cam.lookAt(ctl.target);
      cam.fov = damp(cam.fov, sensorGoal.fov, GLIDE_RATE, dt);
      cam.near = SENSOR_CLIP.near;
      cam.far = Math.max(SENSOR_CLIP.far, cam.position.distanceTo(ctl.target) * 2 + 40);
      cam.updateProjectionMatrix();
      if (
        cam.position.distanceToSquared(sensorGoal.position) < 1e-8 &&
        ctl.target.distanceToSquared(sensorGoal.lookAt) < 1e-8 &&
        Math.abs(cam.fov - sensorGoal.fov) < 1e-3
      ) {
        cam.position.copy(sensorGoal.position);
        cam.quaternion.copy(sensorGoal.quaternion);
        gliding.current = false;
      }
      return;
    }

    if (inSensor.current) {
      // Back to orbiting: the orbit target is already the point the camera looks at.
      inSensor.current = false;
      gliding.current = true;
    }

    const follow = preset === 'robot-follow';
    if (!gliding.current && !follow) return;
    if (follow) {
      const robot = frame.current?.robot.position;
      if (robot) goalTarget.set(...toSceneVec([robot[0], robot[1], FOLLOW_HEIGHT_M / 2]));
      else goalTarget.copy(ctl.target);
    } else if (staticGoal) {
      goalTarget.set(...staticGoal.target);
    }
    offset.copy(cam.position).sub(ctl.target);
    const presetOffset = follow ? followOffset : staticGoal?.offset;
    // While gliding, head for the preset's offset; after the user orbits, keep theirs.
    if (gliding.current && presetOffset) goalOffset.set(...presetOffset);
    else goalOffset.copy(offset);

    ctl.target.set(
      damp(ctl.target.x, goalTarget.x, GLIDE_RATE, dt),
      damp(ctl.target.y, goalTarget.y, GLIDE_RATE, dt),
      damp(ctl.target.z, goalTarget.z, GLIDE_RATE, dt),
    );
    offset.lerp(goalOffset, k);
    cam.position.copy(ctl.target).add(offset);
    cam.fov = damp(cam.fov, ISO_FOV_DEG, GLIDE_RATE, dt);
    const clip = clipPlanes(offset.length());
    cam.near = clip.near;
    cam.far = clip.far;
    cam.updateProjectionMatrix();
    ctl.update();
    if (
      gliding.current &&
      ctl.target.distanceTo(goalTarget) < 0.01 &&
      offset.distanceTo(goalOffset) < 0.01 &&
      Math.abs(cam.fov - ISO_FOV_DEG) < 0.01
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
        fov={ISO_FOV_DEG}
        near={0.1}
        far={200}
      />
      <OrbitControls
        ref={controls}
        makeDefault
        camera={persp ?? undefined}
        enabled={interactive && !sensorView}
        enableDamping
        dampingFactor={0.08}
        enablePan={false}
        minPolarAngle={0.35}
        maxPolarAngle={1.25}
        minDistance={limits.minDistance}
        maxDistance={limits.maxDistance}
        autoRotate={autoOrbit}
        autoRotateSpeed={0.35}
        onStart={() => {
          gliding.current = false;
        }}
      />
    </>
  );
}
