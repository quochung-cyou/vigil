/**
 * Shape-coded status icons: a different silhouette per level (circle,
 * triangle, diamond, octagon), so status survives without colour.
 */
import { toneColor, type Tone } from '@/ui/status';

export interface StatusIconProps {
  tone: Tone;
  size?: number;
  title?: string;
}

const GLYPH_INK = '#141413';

function Shape({ tone }: { tone: Tone }) {
  const fill = toneColor(tone);
  switch (tone) {
    case 'good':
      return (
        <>
          <circle cx="12" cy="12" r="9" fill={fill} />
          <path d="m8 12.2 2.7 2.7L16.2 9.4" stroke={GLYPH_INK} strokeWidth="2" fill="none" />
        </>
      );
    case 'warning':
      return (
        <>
          <path d="M12 3.2 21.4 19.5H2.6Z" fill={fill} strokeLinejoin="round" />
          <path d="M12 9.3v5M12 17v.1" stroke={GLYPH_INK} strokeWidth="2.1" />
        </>
      );
    case 'serious':
      return (
        <>
          <path d="M12 2.5 21.5 12 12 21.5 2.5 12Z" fill={fill} />
          <path d="M12 7.6v5.6M12 16.1v.1" stroke={GLYPH_INK} strokeWidth="2.1" />
        </>
      );
    case 'critical':
      return (
        <>
          <path d="M8.3 2.8h7.4l5.5 5.5v7.4l-5.5 5.5H8.3l-5.5-5.5V8.3Z" fill={fill} />
          <path d="M12 7.3v6M12 16.4v.1" stroke={GLYPH_INK} strokeWidth="2.1" />
        </>
      );
    case 'neutral':
      return (
        <>
          <circle cx="12" cy="12" r="8.4" fill="none" stroke={fill} strokeWidth="1.6" />
          <path d="M12 11v5.2M12 7.8v.1" stroke={fill} strokeWidth="1.8" />
        </>
      );
  }
}

export function StatusIcon({ tone, size = 16, title }: StatusIconProps) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      strokeLinecap="round"
      role={title ? 'img' : undefined}
      aria-hidden={title ? undefined : true}
      focusable="false"
    >
      {title ? <title>{title}</title> : null}
      <Shape tone={tone} />
    </svg>
  );
}
