/**
 * Body display for every 3D view: the rigged mesh or the same body as a
 * point cloud, and the skeleton overlay. One setting for the whole site
 * (the view store), so a choice made on one page holds on the others.
 * `?body=points` and `?skeleton=1` in the URL choose them on load.
 *
 * The points are the simulated body (its surface, skinned with its pose),
 * not a sensor measurement; the caption says so.
 */
import { useEffect } from 'react';
import { useLocation } from 'react-router';
import { isBodyStyle, useViewStore, type BodyStyle } from '@/data/store/viewStore';
import { IconButton } from '@/ui/IconButton';
import { SegmentedControl } from '@/ui/SegmentedControl';
import styles from './BodyStyleControl.module.css';

const OPTIONS: { value: BodyStyle; label: string }[] = [
  { value: 'mesh', label: 'Mesh' },
  { value: 'points', label: 'Points' },
];

/** Apply `?body=` and `?skeleton=` from the URL (on load and when the query changes). */
function useUrlBodyStyle(): void {
  const { search } = useLocation();
  useEffect(() => {
    const params = new URLSearchParams(search);
    const view = useViewStore.getState();
    const body = params.get('body');
    if (isBodyStyle(body)) view.setBodyStyle(body);
    if (params.has('skeleton')) view.setSkeleton(params.get('skeleton') === '1');
  }, [search]);
}

export interface BodyStyleControlProps {
  /** Inside another control bar (no glass of its own, a hairline before it). */
  inline?: boolean;
}

export function BodyStyleControl({ inline = false }: BodyStyleControlProps) {
  useUrlBodyStyle();
  const style = useViewStore((s) => s.bodyStyle);
  const skeleton = useViewStore((s) => s.skeleton);
  const { setBodyStyle, setSkeleton } = useViewStore.getState();
  return (
    <div className={`${styles.control} ${inline ? styles.inline : styles.glass}`}>
      <SegmentedControl<BodyStyle>
        size="sm"
        label="Body"
        value={style}
        onChange={setBodyStyle}
        options={OPTIONS}
      />
      <IconButton
        icon="skeleton"
        label="Skeleton overlay"
        pressed={skeleton}
        size="sm"
        tooltipPlacement="bottom"
        onClick={() => setSkeleton(!skeleton)}
      />
      {style === 'points' ? <span className={styles.caption}>Simulated body</span> : null}
    </div>
  );
}
