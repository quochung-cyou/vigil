/**
 * Click an apartment to zoom into it. A click (not an orbit drag) becomes a
 * ray from the camera to the floor plane; the apartment whose rooms contain
 * the hit is chosen. No raycast against the scene's meshes (thousands of
 * them), so picking costs nothing per pointer move.
 */
import { useThree } from '@react-three/fiber';
import { useEffect, useMemo } from 'react';
import { Plane, Raycaster, Vector2, Vector3 } from 'three';
import type { WingRecording } from '@/data/contract';
import { apartmentPolygons, pickApartment } from '@/data/home/wingDerive';
import { useWingViewStore } from '@/data/home/wingViewStore';
import { fromScene } from '@/scene/coords';

/** A press that moves further than this is an orbit, not a click, pixels. */
const CLICK_SLOP_PX = 5;

export function ApartmentPicker({ wing }: { wing: WingRecording }) {
  const gl = useThree((s) => s.gl);
  const camera = useThree((s) => s.camera);
  const polygons = useMemo(() => apartmentPolygons(wing), [wing]);
  useEffect(() => {
    const el = gl.domElement;
    const ray = new Raycaster();
    const floor = new Plane(new Vector3(0, 1, 0), 0);
    const hit = new Vector3();
    const ndc = new Vector2();
    let down: { x: number; y: number } | null = null;
    const onDown = (e: PointerEvent) => {
      down = { x: e.clientX, y: e.clientY };
    };
    const onUp = (e: PointerEvent) => {
      const start = down;
      down = null;
      if (!start || Math.hypot(e.clientX - start.x, e.clientY - start.y) > CLICK_SLOP_PX) return;
      const r = el.getBoundingClientRect();
      ndc.set(((e.clientX - r.left) / r.width) * 2 - 1, -((e.clientY - r.top) / r.height) * 2 + 1);
      ray.setFromCamera(ndc, camera);
      if (!ray.ray.intersectPlane(floor, hit)) return;
      const id = pickApartment(polygons, fromScene(hit));
      if (id) useWingViewStore.getState().selectApartment(id);
    };
    el.addEventListener('pointerdown', onDown);
    el.addEventListener('pointerup', onUp);
    return () => {
      el.removeEventListener('pointerdown', onDown);
      el.removeEventListener('pointerup', onUp);
    };
  }, [gl, camera, polygons]);
  return null;
}
