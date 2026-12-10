import { GLYPHS, type IconName } from './glyphs';

export interface IconProps {
  name: IconName;
  size?: number;
  /** Accessible name; omit for decorative icons next to a visible label. */
  title?: string;
  className?: string;
}

export function Icon({ name, size = 18, title, className }: IconProps) {
  return (
    <svg
      className={className}
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={1.6}
      strokeLinecap="round"
      strokeLinejoin="round"
      role={title ? 'img' : undefined}
      aria-hidden={title ? undefined : true}
      focusable="false"
    >
      {title ? <title>{title}</title> : null}
      {GLYPHS[name]}
    </svg>
  );
}
