import type { CeilingRadar } from '@/data/radar/ceilingRadar';
import { formatNumber } from '@/lib/format';
import { PALETTE } from '@/scene/materials/palette';
import { BREATH_EXAGGERATION, TRACE_GAIN } from '@/scene/physics/physicsConstants';
import styles from './PhysicsPanels.module.css';

/** What the glows in the scene are, and which of them are not to scale. */
export function SceneKey({ radar }: { radar: CeilingRadar }) {
  const keys = [
    {
      label: `Radar beam · ${formatNumber(radar.carrierHz / 1e9, 1)} GHz, to scale: λ ${formatNumber(radar.wavelengthM * 1000, 2)} mm, ${formatNumber(radar.hpbwDeg, 1)}° wide`,
      color: PALETTE.radar,
    },
    { label: `Resident · chest ×${BREATH_EXAGGERATION}, exaggerated`, color: PALETTE.resident },
    { label: `Trace · chest motion ×${TRACE_GAIN}`, color: PALETTE.radar },
  ];
  return (
    <ul className={styles.legend} aria-label="Scene key">
      {keys.map((k) => (
        <li key={k.label} className={styles.key}>
          <span className={styles.swatch} style={{ background: k.color, color: k.color }} />
          {k.label}
        </li>
      ))}
    </ul>
  );
}
