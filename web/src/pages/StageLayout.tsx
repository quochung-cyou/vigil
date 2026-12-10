import { useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import {
  measuredInsets,
  sameInsets,
  STAGE_INSET_GAP,
  StageInsetsContext,
  type LayoutBox,
  type StageInsets,
} from '@/scene/camera/stageInsets';
import styles from './StageLayout.module.css';

export interface StageLayoutProps {
  /** The full-bleed 3D scene behind everything (usually a <SceneCanvas>). */
  scene: ReactNode;
  /** Top-left: a short title block or chips (keep text minimal). */
  topLeft?: ReactNode;
  /** Top-right: view controls. */
  topRight?: ReactNode;
  /** Left column of glass panels. */
  left?: ReactNode;
  /** Right column of glass panels. */
  right?: ReactNode;
  /** Bottom-left: legend or a small readout. */
  bottomLeft?: ReactNode;
  /** Reserve space at the bottom for the shared playback bar. */
  playback?: boolean;
  /** Mark the page ready for screenshots when it has no 3D readiness signal of its own. */
  ready?: boolean;
}

function boxOf(el: Element | null): LayoutBox | null {
  if (!el) return null;
  const r = el.getBoundingClientRect();
  return { left: r.left, top: r.top, right: r.right, bottom: r.bottom };
}

/**
 * A side column's top in the overlay: below the tallest top slot over its span, and the layout's
 * gap (top slots sit at the overlay's top); '' (the stylesheet's default) without a column.
 */
function columnTop(column: LayoutBox | null, tops: readonly (LayoutBox | null)[]): string {
  if (!column) return '';
  let height = 0;
  for (const t of tops)
    if (t && t.right > column.left && t.left < column.right)
      height = Math.max(height, t.bottom - t.top);
  return `${height > 0 ? Math.ceil(height) + STAGE_INSET_GAP : 0}px`;
}

/**
 * The frame of every 3D-first page: the scene fills the page; glass panels
 * float in fixed slots around it and never block the centre of the model.
 * Narrower than two columns and the least free stage between them (1064 px;
 * web/tools/lib/stageBreakpoint.test.mjs derives it), the scene keeps the top
 * of the page, the slots stack below it at their full height and the whole
 * stage scrolls (StageLayout.module.css).
 *
 * It also measures what its slots cover and gives the scene those insets
 * (stage kit, scene/camera/stageInsets): StageCameraRig and LabelLayer frame
 * the subject and place labels in the free area without per-page numbers.
 */
export function StageLayout({
  scene,
  topLeft,
  topRight,
  left,
  right,
  bottomLeft,
  playback = true,
  ready = true,
}: StageLayoutProps) {
  const stageRef = useRef<HTMLDivElement>(null);
  const sceneRef = useRef<HTMLDivElement>(null);
  const frameRef = useRef<HTMLDivElement>(null);
  const topLeftRef = useRef<HTMLDivElement>(null);
  const topRightRef = useRef<HTMLDivElement>(null);
  const leftRef = useRef<HTMLElement>(null);
  const rightRef = useRef<HTMLElement>(null);
  const bottomLeftRef = useRef<HTMLDivElement>(null);
  const [insets, setInsets] = useState<StageInsets | null>(null);

  const hasTopLeft = Boolean(topLeft);
  const hasTopRight = Boolean(topRight);
  const hasLeft = Boolean(left);
  const hasRight = Boolean(right);
  const hasBottomLeft = Boolean(bottomLeft);
  useLayoutEffect(() => {
    if (!stageRef.current) return undefined;
    const measure = () => {
      // The scene's box (the whole stage, or its top when the slots stack) and its free frame.
      const s = boxOf(sceneRef.current);
      const overlay = boxOf(frameRef.current);
      if (!s || !overlay) return;
      // Each side column starts below every top slot over its span, however tall it grows and
      // however far across it reaches (a header with a second row of chips, controls that wrap).
      const tops = [boxOf(topLeftRef.current), boxOf(topRightRef.current)];
      const left = boxOf(leftRef.current);
      const right = boxOf(rightRef.current);
      stageRef.current?.style.setProperty('--left-top', columnTop(left, tops));
      stageRef.current?.style.setProperty('--right-top', columnTop(right, tops));
      const next = measuredInsets({
        stage: s,
        overlay,
        left,
        right,
        top: tops,
        bottom: [boxOf(bottomLeftRef.current)],
      });
      setInsets((prev) => (sameInsets(prev, next) ? prev : next));
    };
    const observer = new ResizeObserver(measure);
    for (const el of [
      stageRef.current,
      sceneRef.current,
      frameRef.current,
      topLeftRef.current,
      topRightRef.current,
      leftRef.current,
      rightRef.current,
      bottomLeftRef.current,
    ])
      if (el) observer.observe(el);
    measure();
    return () => observer.disconnect();
  }, [hasTopLeft, hasTopRight, hasLeft, hasRight, hasBottomLeft, playback]);

  return (
    <div
      ref={stageRef}
      className={styles.stage}
      data-playback={playback || undefined}
      data-top-left={topLeft ? true : undefined}
      data-top-right={topRight ? true : undefined}
      data-columns={left && right ? 2 : undefined}
      data-page-ready={ready ? 'true' : undefined}
    >
      <div ref={sceneRef} className={styles.scene}>
        <StageInsetsContext.Provider value={insets}>{scene}</StageInsetsContext.Provider>
        <div ref={frameRef} className={styles.frame} aria-hidden="true" />
      </div>
      <div className={styles.overlay}>
        {topLeft ? (
          <div ref={topLeftRef} className={styles.topLeft}>
            {topLeft}
          </div>
        ) : null}
        {topRight ? (
          <div ref={topRightRef} className={styles.topRight}>
            {topRight}
          </div>
        ) : null}
        {left ? (
          <aside ref={leftRef} className={styles.left}>
            {left}
          </aside>
        ) : null}
        {right ? (
          <aside ref={rightRef} className={styles.right}>
            {right}
          </aside>
        ) : null}
        {bottomLeft ? (
          <div ref={bottomLeftRef} className={styles.bottomLeft}>
            {bottomLeft}
          </div>
        ) : null}
      </div>
    </div>
  );
}
