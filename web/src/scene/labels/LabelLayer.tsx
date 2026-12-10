/**
 * The stage kit's one 3D label system. Every 3D label on every page is a
 * StageLabel inside one LabelLayer:
 *  - a glass pill with a short leader line back to its world anchor;
 *  - an optional hover caption (the details stay out of the way until asked);
 *  - collision avoidance (labelLayout.placeLabels): labels never pile up, the
 *    least important give way, and they keep out of the panel insets.
 *
 * Performance: one DOM overlay per canvas; one useFrame projects every
 * anchor and places every label in preallocated typed arrays; positions are
 * written straight to element styles, and only when they change, so no React
 * render happens per frame. Label sizes are measured by a ResizeObserver,
 * never read from layout inside the frame loop.
 */
import { useFrame, useThree } from '@react-three/fiber';
import {
  createContext,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
  type RefObject,
} from 'react';
import { Vector3, type Object3D } from 'three';
import type { Vec3 } from '@/lib/vec';
import type { ScreenInsets } from '@/scene/camera/insets';
import { useStageInsets } from '@/scene/camera/stageInsets';
import { toSceneVec } from '@/scene/coords';
import { labelArrays, placeLabels, type LabelViewport } from './labelLayout';
import styles from './LabelLayer.module.css';

/** Most labels a canvas shows at once [D]; more are refused with a console error. */
const CAPACITY = 256;

interface Entry {
  anchor: Vector3;
  follow: RefObject<Object3D | null> | null;
  offset: Vector3;
  pill: HTMLElement | null;
  leader: HTMLElement | null;
  width: number;
  height: number;
  priority: number;
  pinned: boolean;
  /** Last written state, to skip unchanged style writes. */
  lastX: number;
  lastY: number;
  lastShown: boolean;
}

interface Registry {
  overlay: HTMLDivElement;
  add(entry: Entry): number;
  remove(id: number): void;
  /** Ask for a frame (an on-demand canvas places labels only when it renders). */
  invalidate(): void;
}

const LabelContext = createContext<Registry | null>(null);

export interface LabelLayerProps {
  children?: ReactNode;
  /** Screen pixels covered by panels: labels stay out of them. Default: the page's StageLayout insets. */
  insets?: ScreenInsets;
  /** Leader length, pixels [D]. */
  leader?: number;
}

export function LabelLayer({ children, insets, leader = 18 }: LabelLayerProps) {
  const gl = useThree((s) => s.gl);
  const camera = useThree((s) => s.camera);
  const size = useThree((s) => s.size);
  const invalidate = useThree((s) => s.invalidate);
  const [overlay] = useState(() => {
    const el = document.createElement('div');
    el.className = styles.overlay ?? '';
    return el;
  });
  useEffect(() => {
    const host = gl.domElement.parentElement;
    if (!host) return undefined;
    host.appendChild(overlay);
    return () => {
      overlay.remove();
    };
  }, [gl, overlay]);

  const entries = useRef<(Entry | null)[]>([]);
  const arrays = useMemo(() => labelArrays(CAPACITY), []);
  const registry = useMemo<Registry>(
    () => ({
      overlay,
      add(entry) {
        const list = entries.current;
        let id = list.indexOf(null);
        if (id < 0) {
          if (list.length >= CAPACITY) {
            console.error(`LabelLayer: more than ${CAPACITY} labels on one canvas`);
            return -1;
          }
          id = list.length;
          list.push(entry);
        } else {
          list[id] = entry;
        }
        return id;
      },
      remove(id) {
        if (id >= 0) entries.current[id] = null;
      },
      invalidate,
    }),
    [overlay, invalidate],
  );

  const projected = useMemo(() => new Vector3(), []);
  const measured = useStageInsets();
  const { top = 0, right = 0, bottom = 0, left = 0 } = insets ?? measured ?? {};
  const viewport = useMemo<LabelViewport>(
    () => ({
      width: size.width,
      height: size.height,
      insetTop: top,
      insetRight: right,
      insetBottom: bottom,
      insetLeft: left,
      leader,
      gap: 4,
    }),
    [size.width, size.height, top, right, bottom, left, leader],
  );

  useFrame(() => {
    const list = entries.current;
    const n = list.length;
    for (let i = 0; i < n; i++) {
      const e = list[i];
      arrays.active[i] = 0;
      if (!e || !e.pill || e.width === 0) continue;
      if (e.follow?.current) {
        e.follow.current.getWorldPosition(projected);
        projected.add(e.offset);
      } else {
        projected.copy(e.anchor);
      }
      projected.project(camera);
      if (
        projected.z > 1 ||
        projected.z < -1 ||
        Math.abs(projected.x) > 1 ||
        Math.abs(projected.y) > 1
      )
        continue;
      arrays.anchorX[i] = ((projected.x + 1) / 2) * viewport.width;
      arrays.anchorY[i] = ((1 - projected.y) / 2) * viewport.height;
      arrays.width[i] = e.width;
      arrays.height[i] = e.height;
      arrays.priority[i] = e.priority;
      arrays.pinned[i] = e.pinned ? 1 : 0;
      arrays.active[i] = 1;
    }
    placeLabels(arrays, n, viewport);
    for (let i = 0; i < n; i++) {
      const e = list[i];
      if (!e || !e.pill) continue;
      const shown = (arrays.slot[i] ?? 0) >= 0;
      if (shown !== e.lastShown) {
        e.pill.style.opacity = shown ? '1' : '0';
        e.pill.style.visibility = shown ? 'visible' : 'hidden';
        if (e.leader) e.leader.style.visibility = shown ? 'visible' : 'hidden';
        e.lastShown = shown;
      }
      if (!shown) continue;
      const x = Math.round(arrays.x[i] ?? 0);
      const y = Math.round(arrays.y[i] ?? 0);
      if (x === e.lastX && y === e.lastY) continue;
      e.lastX = x;
      e.lastY = y;
      e.pill.style.transform = `translate3d(${x}px, ${y}px, 0)`;
      if (e.leader) {
        // From the anchor to the nearest corner of the box.
        const ax = arrays.anchorX[i] ?? 0;
        const ay = arrays.anchorY[i] ?? 0;
        const cx = Math.min(Math.max(ax, x), x + e.width);
        const cy = Math.min(Math.max(ay, y), y + e.height);
        const len = Math.hypot(cx - ax, cy - ay);
        const ang = Math.atan2(cy - ay, cx - ax);
        e.leader.style.width = `${len.toFixed(1)}px`;
        e.leader.style.transform = `translate3d(${ax.toFixed(1)}px, ${ay.toFixed(1)}px, 0) rotate(${ang.toFixed(4)}rad)`;
      }
    }
  });

  return <LabelContext.Provider value={registry}>{children}</LabelContext.Provider>;
}

export type LabelTone = 'default' | 'alert' | 'muted' | 'accent';

export interface StageLabelProps {
  /** World anchor (metres), used unless `follow` is set. */
  position?: Vec3;
  /** Anchor to a moving object instead (its world position plus `offset`). */
  follow?: RefObject<Object3D | null>;
  /** Offset from the followed object's origin, world metres. */
  offset?: Vec3;
  title: string;
  /** Shown on hover: details that would clutter the view. */
  caption?: string;
  tone?: LabelTone;
  /** Higher wins a slot when labels compete. */
  priority?: number;
  /** Always shown (on top) even without a free slot. */
  pinned?: boolean;
}

interface LabelElements {
  leader: HTMLDivElement;
  pill: HTMLDivElement;
  title: HTMLSpanElement;
  caption: HTMLSpanElement;
}

/** The label's DOM, built directly: StageLabel sits inside the r3f tree, whose
 *  reconciler creates only three.js objects, so it renders no React DOM. */
function labelElements(): LabelElements {
  const leader = document.createElement('div');
  leader.className = styles.leader ?? '';
  const pill = document.createElement('div');
  pill.className = styles.pill ?? '';
  pill.tabIndex = 0;
  const title = document.createElement('span');
  title.className = styles.title ?? '';
  const caption = document.createElement('span');
  caption.className = styles.caption ?? '';
  pill.append(title);
  return { leader, pill, title, caption };
}

/** One 3D label (pill + leader + hover caption); must sit inside a LabelLayer. Draws nothing in 3D. */
export function StageLabel({
  position,
  follow,
  offset,
  title,
  caption,
  tone = 'default',
  priority = 0,
  pinned = false,
}: StageLabelProps) {
  const registry = useContext(LabelContext);
  const elements = useRef<LabelElements | null>(null);
  const entry = useRef<Entry | null>(null);

  useEffect(() => {
    if (!registry) {
      console.error('StageLabel must be inside a LabelLayer');
      return undefined;
    }
    const els = labelElements();
    registry.overlay.append(els.leader, els.pill);
    elements.current = els;
    const e: Entry = {
      anchor: new Vector3(),
      follow: follow ?? null,
      offset: new Vector3(),
      pill: els.pill,
      leader: els.leader,
      width: 0,
      height: 0,
      priority: 0,
      pinned: false,
      lastX: Number.NaN,
      lastY: Number.NaN,
      lastShown: true,
    };
    entry.current = e;
    const id = registry.add(e);
    // The caption floats outside the pill's box, so a hover never resizes (and re-places) it.
    const observer = new ResizeObserver(() => {
      e.width = els.pill.offsetWidth;
      e.height = els.pill.offsetHeight;
      e.lastX = Number.NaN;
      registry.invalidate();
    });
    observer.observe(els.pill);
    return () => {
      observer.disconnect();
      registry.remove(id);
      els.leader.remove();
      els.pill.remove();
      entry.current = null;
      elements.current = null;
    };
  }, [registry, follow]);

  // Content and anchor effects run after the registration above (effects run in order)
  // and again when it re-registers (`follow` changed), so a fresh label never keeps defaults.
  useEffect(() => {
    const els = elements.current;
    if (!els) return;
    els.title.textContent = title;
    if (caption) {
      els.caption.textContent = caption;
      if (els.caption.parentNode !== els.pill) els.pill.append(els.caption);
    } else {
      els.caption.remove();
    }
    els.pill.dataset.tone = tone;
    els.leader.dataset.tone = tone;
  }, [registry, follow, title, caption, tone]);

  useEffect(() => {
    const e = entry.current;
    if (!e) return;
    if (position) e.anchor.set(...toSceneVec(position));
    if (offset) e.offset.set(...toSceneVec(offset));
    else e.offset.set(0, 0, 0);
    e.priority = priority;
    e.pinned = pinned;
    registry?.invalidate();
  }, [registry, follow, position, offset, priority, pinned]);

  return null;
}
