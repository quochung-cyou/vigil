/**
 * Night lighting for the whole wing: moonlight through the windows (cool,
 * shadowed, its shadow map updated only when something moves:
 * ShadowScheduler), a warm key from the viewer's side, a cool hemisphere
 * fill, and the corridor's night guide lights.
 *
 * No light per room: a wing has 32 rooms, and every light costs a lighting
 * evaluation in every pixel of every material. The guide lights are small
 * emissive step lights (bloom carries their glow), not lights. The light count is fixed
 * for the session, so no material ever recompiles.
 */
import { useLayoutEffect, useMemo, useRef } from 'react';
import { Color, Object3D, type InstancedMesh } from 'three';
import type { WingRecording } from '@/data/contract';
import { boundsOf } from '@/data/home/wingDerive';
import { toSceneVec } from '@/scene/coords';
import { lightRig } from '@/scene/env/lightRig';
import { ShadowScheduler } from '@/scene/env/ShadowScheduler';
import { GLOW, PALETTE } from '@/scene/materials/palette';
import { guideLights } from './guideLights';

/** Step lights: low on the corridor walls (height of the light's centre, its size), metres [D]. */
const GUIDE_HEIGHT_M = 0.3;
const GUIDE_LENGTH_M = 0.16;
const GUIDE_FACE_M = 0.04;
const GUIDE_DEPTH_M = 0.02;

const GUIDE_COLOR = new Color(PALETTE.lampGlow).multiplyScalar(GLOW.medium);

/** Every step light of the wing as one instanced mesh (one draw call), placed once. */
function GuideLights({ wing }: { wing: WingRecording }) {
  const lights = useMemo(() => {
    const corridors = new Set(
      wing.spaces.filter((s) => s.role === 'Corridor').map((s) => s.roomId),
    );
    return wing.layout.rooms
      .filter((r) => corridors.has(r.id))
      .flatMap((r) => guideLights(boundsOf([r.polygon])));
  }, [wing]);
  const mesh = useRef<InstancedMesh>(null);
  useLayoutEffect(() => {
    const m = mesh.current;
    if (!m) return;
    const o = new Object3D();
    lights.forEach((l, i) => {
      o.position.set(...toSceneVec([l.x, l.y, GUIDE_HEIGHT_M]));
      // Scene x is world x, scene z is world −y: a light along world y lies along scene z.
      o.scale.set(
        l.along === 'x' ? GUIDE_LENGTH_M : GUIDE_DEPTH_M,
        GUIDE_FACE_M,
        l.along === 'y' ? GUIDE_LENGTH_M : GUIDE_DEPTH_M,
      );
      o.updateMatrix();
      m.setMatrixAt(i, o.matrix);
    });
    m.instanceMatrix.needsUpdate = true;
  }, [lights]);
  if (lights.length === 0) return null;
  return (
    <instancedMesh ref={mesh} args={[undefined, undefined, lights.length]} frustumCulled={false}>
      <boxGeometry args={[1, 1, 1]} />
      <meshBasicMaterial color={GUIDE_COLOR} toneMapped={false} />
    </instancedMesh>
  );
}

export function WingLighting({
  wing,
  cameraAzimuth,
}: {
  wing: WingRecording;
  cameraAzimuth: number;
}) {
  const rig = useMemo(() => lightRig(wing.layout, cameraAzimuth), [wing.layout, cameraAzimuth]);
  const target = useMemo(() => new Object3D(), []);
  const bound = rig.radius + 1.5;
  return (
    <>
      <ShadowScheduler />
      <primitive object={target} position={toSceneVec(rig.center)} />
      <hemisphereLight args={[PALETTE.fill, PALETTE.ground, 0.42]} />
      <ambientLight intensity={0.06} />
      <directionalLight
        position={toSceneVec(rig.moon)}
        target={target}
        color={PALETTE.moonlight}
        intensity={3.2}
        castShadow
        shadow-mapSize={[2048, 2048]}
        shadow-bias={-0.0004}
        shadow-normalBias={0.025}
        shadow-camera-left={-bound}
        shadow-camera-right={bound}
        shadow-camera-top={bound}
        shadow-camera-bottom={-bound}
        shadow-camera-near={1}
        shadow-camera-far={rig.radius * 2 + 40}
      />
      <directionalLight
        position={toSceneVec(rig.key)}
        target={target}
        color={PALETTE.keyLight}
        intensity={0.4}
      />
      <GuideLights wing={wing} />
    </>
  );
}
