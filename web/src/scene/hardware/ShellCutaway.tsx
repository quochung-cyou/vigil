/**
 * Cuts the robot's shell open on the side facing the camera, so the parts,
 * harness and flows inside stay visible as the turntable orbits.
 *
 * One clipping plane is attached to the given shell materials (the product
 * model's and the CAD's) for the component's lifetime, so their shaders
 * compile once; toggling the cutaway only moves the plane: through the
 * robot's axis when on, far away when off.
 */
import { useFrame } from '@react-three/fiber';
import { useEffect, useMemo } from 'react';
import { Plane, Vector3, type Material } from 'three';

const PARKED = 1e4;

export function ShellCutaway({
  on,
  materials,
}: {
  on: () => boolean;
  /** Stable list (memoised by the caller): every material the cut applies to. */
  materials: readonly Material[];
}) {
  const plane = useMemo(() => new Plane(new Vector3(1, 0, 0), PARKED), []);
  const dir = useMemo(() => new Vector3(), []);
  // Attached while rendering (idempotent), so the shell's program is compiled
  // with the plane before the first frame instead of being rebuilt after it.
  const targets = useMemo(() => {
    const list = [...materials];
    for (const mat of list) {
      if (!mat.clippingPlanes?.includes(plane)) {
        mat.clippingPlanes = [plane];
        mat.clipShadows = true;
        mat.needsUpdate = true;
      }
    }
    return list;
  }, [materials, plane]);

  useEffect(() => {
    return () => {
      for (const mat of targets) {
        mat.clippingPlanes = [];
        mat.needsUpdate = true;
      }
    };
  }, [targets, plane]);

  useFrame(({ camera }) => {
    if (!on()) {
      plane.constant = PARKED;
      return;
    }
    // Normal points away from the camera (horizontally); fragments on the camera's side have negative distance and are clipped.
    dir.set(-camera.position.x, 0, -camera.position.z);
    if (dir.lengthSq() < 1e-9) dir.set(1, 0, 0);
    plane.normal.copy(dir.normalize());
    plane.constant = 0;
  });
  return null;
}
