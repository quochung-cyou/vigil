/**
 * Wraps a person's rigged figure and gives it the point-cloud body and the
 * skeleton overlay, switched by the view store (bodyStyle, skeleton) in
 * every 3D view.
 *
 * The points are built from the figure's own skinned meshes once they have
 * loaded and are skinned with the same bones (bodyPointsBuild), so they
 * follow whatever drives the figure — clips today, a recorded pose
 * tomorrow — without this code knowing which. They hang under the figure's
 * root, so an absent person's points are hidden with the figure.
 *
 * Switching is allocation-free and compiles nothing: both styles stay
 * mounted, the points built in idle time once the scene is on screen (at
 * once when the view already asks for them). For their first frames the
 * points are drawn with every vertex outside the clip volume (buffers
 * upload, programs build, nothing shows), while the figure itself draws its
 * meshes below the floor for the same reason; only then does the chosen
 * style apply. In points mode the
 * figure's meshes leave every camera (layer mask 0) and stop casting
 * shadows (so the shadow maps re-render once without them); in mesh mode
 * they are restored exactly.
 */
import { useFrame } from '@react-three/fiber';
import { useEffect, useMemo, useRef, type ReactNode, type RefObject } from 'react';
import type { Group, Object3D, SkinnedMesh } from 'three';
import type { Role } from '@/data/contract';
import { useViewStore, type BodyStyle } from '@/data/store/viewStore';
import { onIdle } from '@/lib/idle';
import { READY_AFTER_FRAMES } from '@/scene/SceneReady';
import { attachFigurePoints, type FigurePoints } from './bodyPointsBuild';
import { createBodyPointsMaterial, createSkeletonMaterial, MIN_DOT_PX } from './bodyPointsMaterial';
import { isVigilPoints } from './SkinnedPoints';
import { bodyColor, JOINT_COLOR, RIM_GLOW, SKELETON_COLOR } from './pointsStyle';

/** Frames the points are drawn hidden after they attach (the figure warms for 2) [D]. */
const WARM_FRAMES = 2;

interface Attached {
  root: Object3D;
  points: FigurePoints;
  warm: number;
  applied: BodyStyle | null;
  masks: number[];
  casts: boolean[];
}

function hasFigureMesh(o: Object3D): boolean {
  const stack: Object3D[] = [o];
  while (stack.length) {
    const n = stack.pop();
    if (!n || isVigilPoints(n)) continue;
    if ((n as SkinnedMesh).isSkinnedMesh) return true;
    for (const c of n.children) stack.push(c);
  }
  return false;
}

/** The figure's root among the wrapper's children: the one carrying skinned meshes. */
function figureRoot(wrap: Group): Object3D | null {
  for (const c of wrap.children) if (hasFigureMesh(c)) return c;
  return null;
}

function showMeshes(a: Attached, on: boolean): void {
  a.points.meshes.all.forEach((m, i) => {
    m.layers.mask = on ? (a.masks[i] ?? 1) : 0;
    m.castShadow = on ? (a.casts[i] ?? true) : false;
  });
}

/** Restore the figure's meshes and release the points (shared buffers go with their last user). */
function detach(ref: { current: Attached | null }): void {
  const a = ref.current;
  if (!a) return;
  showMeshes(a, true);
  a.points.release();
  ref.current = null;
}

function shownLevel(points: FigurePoints): number {
  const reps = points.meshes.representative;
  for (let l = 0; l < reps.length; l += 1) if (reps[l]?.visible) return l;
  return 0;
}

function FigurePointsDriver({ wrap, role }: { wrap: RefObject<Group | null>; role: Role }) {
  const body = useMemo(() => createBodyPointsMaterial(bodyColor(role), RIM_GLOW), [role]);
  const skeleton = useMemo(() => createSkeletonMaterial(SKELETON_COLOR, JOINT_COLOR), []);
  const attached = useRef<Attached | null>(null);
  // The points are built in idle time once the scene is on screen (READY_AFTER_FRAMES), one
  // figure per idle period, unless the viewer already asked for points or the skeleton: in
  // mesh mode none of it shows, and building every figure's points in the first frame was a
  // second or more of the page's entry. Switching stays allocation-free once built.
  const frames = useRef(0);
  const granted = useRef(false);
  const cancelIdle = useRef<(() => void) | null>(null);

  useEffect(
    () => () => {
      cancelIdle.current?.();
      cancelIdle.current = null;
      detach(attached);
      body.dispose();
      skeleton.dispose();
    },
    [body, skeleton],
  );

  useFrame((state) => {
    const group = wrap.current;
    if (!group) return;
    let a = attached.current;
    if (!a || a.root.parent !== group) {
      if (!granted.current) {
        const view = useViewStore.getState();
        if (view.bodyStyle !== 'points' && !view.skeleton) {
          frames.current += 1;
          if (frames.current >= READY_AFTER_FRAMES && !cancelIdle.current)
            cancelIdle.current = onIdle(() => {
              granted.current = true;
            });
          return;
        }
        granted.current = true;
      }
      detach(attached);
      const root = figureRoot(group);
      if (!root) return;
      const points = attachFigurePoints(root, root, body, skeleton);
      if (!points) return;
      a = {
        root,
        points,
        warm: WARM_FRAMES,
        applied: null,
        masks: points.meshes.all.map((m) => m.layers.mask),
        casts: points.meshes.all.map((m) => m.castShadow),
      };
      attached.current = a;
    }
    const viewportH = state.size.height * state.viewport.dpr;
    body.uniforms.uViewportH.value = viewportH;
    body.uniforms.uMinPx.value = MIN_DOT_PX * state.viewport.dpr;
    skeleton.uniforms.uViewportH.value = viewportH;
    const { points } = a;
    if (a.warm > 0) {
      a.warm -= 1;
      body.uniforms.uHide.value = 1;
      skeleton.uniforms.uHide.value = 1;
      for (const p of points.body) p.visible = true;
      points.skeleton.visible = true;
      return;
    }
    body.uniforms.uHide.value = 0;
    skeleton.uniforms.uHide.value = 0;
    const view = useViewStore.getState();
    const asPoints = view.bodyStyle === 'points';
    for (const p of points.body) p.visible = asPoints;
    points.skeleton.visible = view.skeleton;
    if (a.applied !== view.bodyStyle) {
      showMeshes(a, !asPoints);
      a.applied = view.bodyStyle;
    }
    if (asPoints) {
      const level = points.levels[shownLevel(points)] ?? points.levels[0];
      const finest = points.levels[0]?.count ?? 1;
      if (level) {
        points.drawFraction.value = level.count / finest;
        body.uniforms.uSize.value = level.sizeM;
      }
    }
  });
  return null;
}

/** A person's figure (the children) with its point-cloud body and skeleton overlay. */
export function BodyStyled({ role, children }: { role: Role; children: ReactNode }) {
  const wrap = useRef<Group>(null);
  return (
    <group ref={wrap}>
      {children}
      <FigurePointsDriver wrap={wrap} role={role} />
    </group>
  );
}
