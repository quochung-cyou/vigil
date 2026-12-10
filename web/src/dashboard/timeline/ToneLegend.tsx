import { StatusIcon } from '@/ui/icons/StatusIcon';
import type { Tone } from '@/ui/status';
import styles from './StateTimeline.module.css';

const TONE_TEXT: Record<Tone, string> = {
  good: 'Settled',
  warning: 'Watch',
  serious: 'At risk',
  critical: 'On the floor',
  neutral: 'Private / out of view',
};

/** Legend for tone-coloured ribbons: shape-coded icon plus a plain label per tone. */
export function ToneLegend({ tones }: { tones: readonly Tone[] }) {
  return (
    <ul className={styles.legend}>
      {tones.map((tone) => (
        <li key={tone} className={styles.legendItem}>
          <StatusIcon tone={tone} size={12} />
          <span>{TONE_TEXT[tone]}</span>
        </li>
      ))}
    </ul>
  );
}
