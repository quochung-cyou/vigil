import type { LightMode } from '@/data/contract';
import { formatNumber } from '@/lib/format';
import { IconButton } from '@/ui/IconButton';
import { SegmentedControl } from '@/ui/SegmentedControl';
import styles from './HardwareControls.module.css';

export interface HardwareControlsProps {
  exploded: boolean;
  onExploded: (exploded: boolean) => void;
  light: LightMode;
  onLight: (light: LightMode) => void;
  neckM: number;
  neckMaxM: number;
  onNeck: (neckM: number) => void;
  shutterOpen: boolean;
  onShutter: (open: boolean) => void;
}

const LIGHTS: { value: LightMode; label: string }[] = [
  { value: 'Off', label: 'Off' },
  { value: 'AmberPath', label: 'Path' },
  { value: 'Attention', label: 'Pulse' },
  { value: 'Talking', label: 'Talk' },
];

/** One glass bar of controls: view, light ring, neck, shutter. */
export function HardwareControls(p: HardwareControlsProps) {
  return (
    <div className={styles.bar} role="group" aria-label="Robot model controls">
      <SegmentedControl<'assembled' | 'exploded'>
        size="sm"
        label="View"
        value={p.exploded ? 'exploded' : 'assembled'}
        onChange={(v) => p.onExploded(v === 'exploded')}
        options={[
          { value: 'assembled', label: 'Assembled' },
          { value: 'exploded', label: 'Exploded' },
        ]}
      />
      <span className={styles.divider} aria-hidden />
      <span className={styles.caption}>Light</span>
      <SegmentedControl<LightMode>
        size="sm"
        label="Light ring"
        value={p.light}
        onChange={p.onLight}
        options={LIGHTS}
      />
      <span className={styles.divider} aria-hidden />
      <label className={styles.neck}>
        <span className={styles.caption}>Neck</span>
        <input
          type="range"
          min={0}
          max={p.neckMaxM}
          step={0.01}
          value={p.neckM}
          onChange={(e) => p.onNeck(Number(e.currentTarget.value))}
          className={styles.slider}
        />
        <span className={styles.value}>{formatNumber(p.neckM * 1000, 0)} mm</span>
      </label>
      <span className={styles.divider} aria-hidden />
      <IconButton
        icon="sensor"
        size="sm"
        label={p.shutterOpen ? 'Close camera shutter' : 'Open camera shutter'}
        pressed={p.shutterOpen}
        tooltipPlacement="bottom"
        onClick={() => p.onShutter(!p.shutterOpen)}
      />
    </div>
  );
}
