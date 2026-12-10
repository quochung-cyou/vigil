/**
 * One sensor's measured cloud at the playback time: the frame it measured
 * at or before that time (never one from the future), drawn from a GPU
 * buffer sized once for the largest frame and refilled in place when the
 * frame changes (a copy into the same array and a ranged upload: no new
 * buffer, no allocation, no compile). Its first frames are drawn with every
 * vertex clipped, so the buffer and the program exist before it shows.
 *
 * `time` is the recording time to show (default: the playback clock).
 */
import { useFrame } from '@react-three/fiber';
import { useEffect, useMemo, useRef } from 'react';
import {
  BufferGeometry,
  DynamicDrawUsage,
  InterleavedBuffer,
  InterleavedBufferAttribute,
  Matrix4,
  Points,
  Sphere,
  Vector3,
} from 'three';
import { currentTime } from '@/data/store/playbackStore';
import { cloudFrameAt, maxFramePoints, RECORD_INT16 } from './cloudFormat';
import { createCloudMaterial } from './cloudMaterial';
import type { SensorCloud as Cloud } from './cloudStore';
import { classColor, personClass, type CloudColors } from './cloudStyle';

/** Frames drawn hidden after mount (upload and compile before showing) [D]. */
const WARM_FRAMES = 2;

/** World (x east, y north, z up) to scene (y up): (x, y, z) → (x, z, −y). */
const WORLD_TO_SCENE = new Matrix4().set(1, 0, 0, 0, 0, 0, 1, 0, 0, -1, 0, 0, 0, 0, 0, 1);

export interface SensorCloudProps {
  cloud: Cloud;
  colors?: CloudColors;
  time?: () => number;
}

export function SensorCloud({ cloud, colors = 'depth', time = currentTime }: SensorCloudProps) {
  const manifest = cloud.manifest;
  const records = cloud.records;
  if (!manifest || !records) throw new Error(`sensor cloud ${cloud.sensorId} is not ready`);

  const built = useMemo(() => {
    const capacity = Math.max(1, maxFramePoints(manifest));
    const buffer = new InterleavedBuffer(new Int16Array(capacity * RECORD_INT16), RECORD_INT16);
    buffer.setUsage(DynamicDrawUsage);
    const geometry = new BufferGeometry();
    geometry.setAttribute('position', new InterleavedBufferAttribute(buffer, 3, 0, false));
    geometry.setAttribute('aRec', new InterleavedBufferAttribute(buffer, 1, 3, false));
    geometry.setDrawRange(0, 0);
    // Bounds of the whole i16 range around the origin, in record units (never recomputed).
    geometry.boundingSphere = new Sphere(new Vector3(), 32768 * Math.sqrt(3));
    const material = createCloudMaterial(
      manifest.classNames.map(classColor),
      personClass(manifest.classNames),
    );
    material.uniforms.uPitch.value = cloud.pitchRad;
    const points = new Points(geometry, material);
    points.matrixAutoUpdate = false;
    points.matrix
      .copy(WORLD_TO_SCENE)
      .multiply(new Matrix4().makeTranslation(...manifest.origin))
      .multiply(new Matrix4().makeScale(manifest.unitM, manifest.unitM, manifest.unitM));
    points.frustumCulled = false;
    return { buffer, geometry, material, points, capacity };
  }, [manifest, cloud.pitchRad]);

  useEffect(
    () => () => {
      built.geometry.dispose();
      built.material.dispose();
    },
    [built],
  );

  const shown = useRef({ frame: -2, warm: WARM_FRAMES });

  useFrame((state) => {
    const { buffer, geometry, material, points } = built;
    const u = material.uniforms;
    u.uViewportH.value = state.size.height * state.viewport.dpr;
    u.uClasses.value = colors === 'classes' ? 1 : 0;
    const s = shown.current;
    if (s.warm > 0) {
      s.warm -= 1;
      u.uHide.value = 1;
      points.visible = true;
      geometry.setDrawRange(0, built.capacity);
      return;
    }
    u.uHide.value = 0;
    const index = cloudFrameAt(manifest, time());
    if (index === s.frame) return;
    s.frame = index;
    const f = index >= 0 ? manifest.frames[index] : undefined;
    if (!f || f.count === 0) {
      points.visible = false;
      geometry.setDrawRange(0, 0);
      return;
    }
    // Refill the same array with this frame's records and upload just that range.
    const array = buffer.array as Int16Array;
    const n = f.count * RECORD_INT16;
    const from = f.offset * RECORD_INT16;
    for (let i = 0; i < n; i += 1) array[i] = records[from + i] ?? 0;
    buffer.clearUpdateRanges();
    buffer.addUpdateRange(0, n);
    buffer.needsUpdate = true;
    geometry.setDrawRange(0, f.count);
    const [x, y, z] = f.sensorPosition;
    u.uSensor.value.set(x, z, -y);
    points.visible = true;
  });

  return <primitive object={built.points} />;
}
