/**
 * Hands the magnified wavefront inset what only the 3D view knows, every
 * frame: how many screen pixels one metre covers at the chest (so the inset
 * can state its magnification over the view) and the resident's recorded
 * chest excursion. Writes INSET_PROBE; allocates nothing.
 */
import { useFrame } from '@react-three/fiber';
import { Vector3 } from 'three';
import type { Vec3 } from '@/lib/vec';
import { useSceneFrame } from '@/scene/frame/sceneFrameContext';
import { INSET_PROBE } from './wavefronts';

const a = new Vector3();
const b = new Vector3();
const right = new Vector3();
/** Probe length, metres (a centimetre keeps the projection linear). */
const PROBE_M = 0.01;

export function InsetProbe({ target, residentId, distanceM }: { target: Vec3; residentId: string; distanceM: number }) {
  const frame = useSceneFrame();
  useFrame(({ camera, size }) => {
    // Floor plan (x, y, z) → scene (x, z, −y).
    a.set(target[0], target[2], -target[1]);
    right.setFromMatrixColumn(camera.matrixWorld, 0).multiplyScalar(PROBE_M);
    b.copy(a).add(right);
    a.project(camera);
    b.project(camera);
    const px = Math.hypot(((b.x - a.x) * size.width) / 2, ((b.y - a.y) * size.height) / 2);
    INSET_PROBE.viewPxPerM = px / PROBE_M;
    INSET_PROBE.distanceM = distanceM;
    const people = frame.current?.people;
    let breath = 0;
    if (people) {
      for (let i = 0; i < people.length; i += 1) {
        const p = people[i];
        if (p && p.id === residentId) breath = p.breathM ?? 0;
      }
    }
    INSET_PROBE.breathM = breath;
  });
  return null;
}
