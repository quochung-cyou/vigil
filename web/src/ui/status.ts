/**
 * Status levels are reserved for alarms and person states. They are always
 * rendered as an icon plus a text label, never as colour alone.
 */
export type StatusLevel = 'good' | 'warning' | 'serious' | 'critical';
export type Tone = StatusLevel | 'neutral';

export const STATUS_LABEL: Record<Tone, string> = {
  good: 'Good',
  warning: 'Warning',
  serious: 'Serious',
  critical: 'Critical',
  neutral: 'Info',
};

const RANK: Record<Tone, number> = { neutral: 0, good: 1, warning: 2, serious: 3, critical: 4 };

export function toneRank(tone: Tone): number {
  return RANK[tone];
}

export function worstTone(tones: readonly Tone[]): Tone {
  return tones.reduce<Tone>((worst, t) => (RANK[t] > RANK[worst] ? t : worst), 'neutral');
}

/** CSS colour for a tone (use for icons, rings and fills, never for text). */
export function toneColor(tone: Tone): string {
  return `var(--status-${tone})`;
}
