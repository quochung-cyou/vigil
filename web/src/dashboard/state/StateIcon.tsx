import type { PersonState } from '@/data/contract';
import { STATE_ICONS } from './stateIcons';
import { stateLabel } from './stateText';

export interface StateIconProps {
  state: PersonState;
  size?: number;
  /** Stroke colour; defaults to the current text colour. */
  color?: string;
  /** Give the icon an accessible name (omit when a visible label sits next to it). */
  labelled?: boolean;
}

/** Pictogram for a person state. Always paired with a text label or tooltip. */
export function StateIcon({ state, size = 18, color = 'currentColor', labelled }: StateIconProps) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke={color}
      strokeWidth={1.6}
      strokeLinecap="round"
      strokeLinejoin="round"
      role={labelled ? 'img' : undefined}
      aria-hidden={labelled ? undefined : true}
      focusable="false"
    >
      {labelled ? <title>{stateLabel(state)}</title> : null}
      {STATE_ICONS[state]}
    </svg>
  );
}
