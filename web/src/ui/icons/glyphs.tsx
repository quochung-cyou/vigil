/**
 * Stroke glyphs on a 24×24 grid (1.6 px stroke, round caps), drawn for this
 * project. Rendered by <Icon>.
 */
import type { ReactNode } from 'react';

export const GLYPHS = {
  twin: (
    <>
      <path d="M12 3 20 7.5v9L12 21l-8-4.5v-9Z" />
      <path d="M4 7.5 12 12l8-4.5M12 12v9" />
    </>
  ),
  ward: (
    <>
      <rect x="3.5" y="3.5" width="7" height="7" rx="1.5" />
      <rect x="13.5" y="3.5" width="7" height="7" rx="1.5" />
      <rect x="3.5" y="13.5" width="7" height="7" rx="1.5" />
      <rect x="13.5" y="13.5" width="7" height="7" rx="1.5" />
    </>
  ),
  wing: (
    <>
      <rect x="3" y="3.5" width="18" height="17" rx="1.5" />
      <path d="M10 3.5v17M14 3.5v17M3 9.2h7M3 14.8h7M14 9.2h7M14 14.8h7" />
    </>
  ),
  resident: (
    <>
      <circle cx="12" cy="7.5" r="3.5" />
      <path d="M5 20.5c.8-4 3.6-6.5 7-6.5s6.2 2.5 7 6.5" />
    </>
  ),
  devices: (
    <>
      <rect x="6" y="6" width="12" height="12" rx="2" />
      <rect x="9.5" y="9.5" width="5" height="5" rx="1" />
      <path d="M9 3v3M15 3v3M9 18v3M15 18v3M3 9h3M3 15h3M18 9h3M18 15h3" />
    </>
  ),
  physics: (
    <>
      <path d="M2.5 12c1.6-5 3.2-5 4.8 0s3.2 5 4.7 0 3.2-5 4.8 0 3.1 5 4.7 0" />
    </>
  ),
  play: <path d="M8 5.5v13l10.5-6.5Z" fill="currentColor" stroke="none" />,
  pause: (
    <>
      <rect x="6.5" y="5.5" width="3.8" height="13" rx="1" fill="currentColor" stroke="none" />
      <rect x="13.7" y="5.5" width="3.8" height="13" rx="1" fill="currentColor" stroke="none" />
    </>
  ),
  loop: (
    <>
      <path d="M17 3.5 20 6.5l-3 3" />
      <path d="M20 6.5H8a4 4 0 0 0-4 4V12" />
      <path d="M7 20.5 4 17.5l3-3" />
      <path d="M4 17.5h12a4 4 0 0 0 4-4V12" />
    </>
  ),
  back: (
    <>
      <path d="M11 6.5 5.5 12l5.5 5.5" />
      <path d="M18.5 6.5 13 12l5.5 5.5" />
    </>
  ),
  forward: (
    <>
      <path d="M13 6.5 18.5 12 13 17.5" />
      <path d="M5.5 6.5 11 12l-5.5 5.5" />
    </>
  ),
  layers: (
    <>
      <path d="m12 3.5 8.5 4.5-8.5 4.5L3.5 8Z" />
      <path d="m3.5 12 8.5 4.5 8.5-4.5" />
      <path d="m3.5 16 8.5 4.5 8.5-4.5" />
    </>
  ),
  table: (
    <>
      <rect x="3.5" y="4.5" width="17" height="15" rx="2" />
      <path d="M3.5 9.5h17M3.5 14.5h17M10 9.5v10" />
    </>
  ),
  chart: (
    <>
      <path d="M4 4v16h16" />
      <path d="m7.5 14.5 3.5-4 3 2.5 4.5-6" />
    </>
  ),
  robot: (
    <>
      <rect x="7" y="3.5" width="10" height="6" rx="3" />
      <path d="M12 9.5v4" />
      <path d="M5 20.5a7 7 0 0 1 14 0Z" />
    </>
  ),
  sensor: (
    <>
      <circle cx="12" cy="10" r="3" />
      <path d="M5.5 4.5a9 9 0 0 0 0 11M18.5 4.5a9 9 0 0 1 0 11" />
      <path d="M12 13v7.5M9 20.5h6" />
    </>
  ),
  live: (
    <>
      <circle cx="12" cy="12" r="2.5" fill="currentColor" />
      <path d="M7.5 7.5a6.4 6.4 0 0 0 0 9M16.5 7.5a6.4 6.4 0 0 1 0 9" />
    </>
  ),
  replay: (
    <>
      <path d="M4.5 12a7.5 7.5 0 1 0 2.2-5.3" />
      <path d="M4.5 3.5v3.7h3.7" />
      <path d="M12 8.5V12l2.5 2" />
    </>
  ),
  day: (
    <>
      <path d="M15.5 4.2a8 8 0 1 0 4.3 11.1 6.4 6.4 0 0 1-4.3-11.1Z" />
      <path d="M18.5 3v2.5M17.25 4.25h2.5" />
    </>
  ),
  heart: (
    <path d="M12 20s-7.5-4.4-7.5-10.2A4.3 4.3 0 0 1 12 7.3a4.3 4.3 0 0 1 7.5 2.5C19.5 15.6 12 20 12 20Z" />
  ),
  hardware: (
    <>
      <path d="M12 3v4M8.5 5.5l7 0" />
      <rect x="7.5" y="7" width="9" height="5.5" rx="2.75" />
      <path d="M12 12.5v2.5" />
      <path d="M4.5 20.5a7.5 5.5 0 0 1 15 0Z" />
    </>
  ),
  bell: (
    <>
      <path d="M6 16.5V11a6 6 0 0 1 12 0v5.5l1.5 2h-15Z" />
      <path d="M10 20.5a2 2 0 0 0 4 0" />
    </>
  ),
  eye: (
    <>
      <path d="M2.5 12s3.5-6 9.5-6 9.5 6 9.5 6-3.5 6-9.5 6-9.5-6-9.5-6Z" />
      <circle cx="12" cy="12" r="2.5" />
    </>
  ),
  close: <path d="M6 6l12 12M18 6 6 18" />,
  menu: <path d="M4 7h16M4 12h16M4 17h16" />,
  arrowRight: <path d="M5 12h14M13 6l6 6-6 6" />,
  info: (
    <>
      <circle cx="12" cy="12" r="8.5" />
      <path d="M12 11v5.5M12 7.6v.2" />
    </>
  ),
  cloud: (
    <>
      <path d="M12 3.5 4 18.5h16Z" strokeOpacity="0.45" />
      <path d="M8.5 14.5h.1M12 14.5h.1M15.5 14.5h.1M10.2 11h.1M13.8 11h.1M12 7.6h.1M6.8 18h.1M10.4 18h.1M13.6 18h.1M17.2 18h.1" strokeWidth="2.4" />
    </>
  ),
  skeleton: (
    <>
      <circle cx="12" cy="4.8" r="2.2" />
      <path d="M12 7.4v6.6M7 9.6l5-1 5 1M7 9.6l-1.3 4.6M17 9.6l1.3 4.6M12 14l-3 6.6M12 14l3 6.6" />
    </>
  ),
  check: <path d="M5 12.5 10 17.5 19 7" />,
  chevronDown: <path d="M6 9.5 12 15.5 18 9.5" />,
  plus: <path d="M12 5v14M5 12h14" />,
  qr: (
    <>
      <rect x="4" y="4" width="6" height="6" rx="1" />
      <rect x="14" y="4" width="6" height="6" rx="1" />
      <rect x="4" y="14" width="6" height="6" rx="1" />
      <path d="M14 14h2.5v2.5H14ZM18 14h2M14 18.5V20M17 18h3v2h-3" />
    </>
  ),
} satisfies Record<string, ReactNode>;

export type IconName = keyof typeof GLYPHS;
