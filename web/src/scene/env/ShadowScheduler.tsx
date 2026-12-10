/**
 * Renders the shadow maps only when they would change. three.js otherwise
 * re-renders every shadow map every frame (a full depth pass over every
 * caster), although most of the time nothing that casts a shadow moves: the
 * apartment is static, and for long stretches of the night the robot is
 * docked and the resident lies in bed (a point cloud, which casts none).
 *
 * Each frame, after every component has moved its objects (priority 0) and
 * before the finishing pass renders (priority 1), the world matrices are
 * brought up to date and the shadow fingerprint (shadowFingerprint.ts) is
 * compared with the last one; only a difference triggers a shadow render.
 * Exact: when nothing changed, the previous shadow maps are what a new
 * render would produce.
 */
import { useFrame, useThree } from '@react-three/fiber';
import { useEffect, useMemo } from 'react';
import { Fingerprint, shadowInputsChanged } from './shadowFingerprint';

/** After every component's frame update, before the finishing pass renders. */
const PRIORITY = 0.5;

export function ShadowScheduler() {
  const gl = useThree((s) => s.gl);
  const scene = useThree((s) => s.scene);
  const fp = useMemo(() => new Fingerprint(), []);

  useEffect(() => {
    gl.shadowMap.autoUpdate = false;
    gl.shadowMap.needsUpdate = true;
    return () => {
      gl.shadowMap.autoUpdate = true;
    };
  }, [gl]);

  useFrame(() => {
    if (!gl.shadowMap.enabled) return;
    scene.updateMatrixWorld();
    if (shadowInputsChanged(scene, fp)) gl.shadowMap.needsUpdate = true;
  }, PRIORITY);

  return null;
}
