/** Display formatting for clocks, durations and numbers. Pure; locale fixed for stable output. */

const LOCALE = 'en-GB';
const DAY_S = 24 * 3600;

function pad2(n: number): string {
  return n < 10 ? `0${n}` : String(n);
}

/**
 * Wall-clock label for a time of day given as seconds after local midnight,
 * e.g. `formatClock(3 * 3600 + 125)` → "03:02:05". Wraps past midnight.
 */
export function formatClock(secondsAfterMidnight: number, withSeconds = true): string {
  const s = Math.floor(((secondsAfterMidnight % DAY_S) + DAY_S) % DAY_S);
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const sec = s % 60;
  return withSeconds ? `${pad2(h)}:${pad2(m)}:${pad2(sec)}` : `${pad2(h)}:${pad2(m)}`;
}

/** Recording time `t` → wall clock, using `RecordingMeta.startClockS`. */
export function formatRecordingClock(startClockS: number, t: number, withSeconds = true): string {
  return formatClock(startClockS + t, withSeconds);
}

/**
 * Night clock of a wall clock (seconds after local midnight): before noon
 * belongs to the previous evening's night (vigil_contract::calendar::night_clock).
 */
export function nightClock(wallClockS: number): number {
  return wallClockS < DAY_S / 2 ? wallClockS + DAY_S : wallClockS;
}

/**
 * Local date and time of recording time `t`, "YYYY-MM-DDTHH:MM:SS.mmm": the
 * evening `date` (`RecordingMeta.calendar.date`) at midnight, plus the night
 * clock of `startClockS`, plus `t`. The contract's one rule
 * (vigil_contract::calendar::wall_time); its examples are in
 * `contract/generated/wallClockCases.json`. Times are local to the site's
 * timezone (`calendar.timezone`); this is calendar arithmetic, not a conversion.
 */
export function recordingDateTime(date: string, startClockS: number, t: number): string {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(date);
  const midnight = m ? Date.UTC(Number(m[1]), Number(m[2]) - 1, Number(m[3])) : NaN;
  if (!m || new Date(midnight).toISOString().slice(0, 10) !== date) {
    throw new Error(`recordingDateTime: ${JSON.stringify(date)} is not a YYYY-MM-DD date`);
  }
  const ms = midnight + Math.round((nightClock(startClockS) + t) * 1000);
  return new Date(ms).toISOString().slice(0, 23);
}

/** Human duration: "8 s", "2 min 05 s", "1 h 04 min". Negative input is treated as 0. */
export function formatDuration(seconds: number): string {
  const s = Math.max(0, Math.floor(seconds));
  if (s < 60) return `${s} s`;
  const m = Math.floor(s / 60);
  if (m < 60) return `${m} min ${pad2(s % 60)} s`;
  const h = Math.floor(m / 60);
  return `${h} h ${pad2(m % 60)} min`;
}

/** Compact timer: "0:08", "2:05", "1:04:09". */
export function formatTimer(seconds: number): string {
  const s = Math.max(0, Math.floor(seconds));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const sec = s % 60;
  return h > 0 ? `${h}:${pad2(m)}:${pad2(sec)}` : `${m}:${pad2(sec)}`;
}

const numberFormats = new Map<number, Intl.NumberFormat>();

/** Fixed-decimal number with locale grouping; "–" for non-finite values. */
export function formatNumber(value: number, digits = 1): string {
  if (!Number.isFinite(value)) return '–';
  let fmt = numberFormats.get(digits);
  if (!fmt) {
    fmt = new Intl.NumberFormat(LOCALE, {
      minimumFractionDigits: digits,
      maximumFractionDigits: digits,
    });
    numberFormats.set(digits, fmt);
  }
  return fmt.format(value);
}

/** A robot's linear speed (m/s), at one resolution wherever it is shown: "0.55". */
export function formatSpeed(metresPerSecond: number): string {
  return formatNumber(metresPerSecond, 2);
}

/** Signed number with a true minus sign: "+0.4", "−1.2", "0.0". */
export function formatSigned(value: number, digits = 1): string {
  if (!Number.isFinite(value)) return '–';
  const body = formatNumber(Math.abs(value), digits);
  const isZero = Number(body.replace(/,/g, '')) === 0;
  if (isZero) return body;
  return value > 0 ? `+${body}` : `−${body}`;
}

export function formatPercent(fraction: number, digits = 0): string {
  return `${formatNumber(fraction * 100, digits)}%`;
}

/** "3 min ago" style label for the gap between an event and "now" on the recording clock. */
export function formatAgo(eventT: number, nowT: number): string {
  const dt = nowT - eventT;
  if (dt < 5) return 'just now';
  if (dt < 60) return `${Math.floor(dt)} s ago`;
  if (dt < 3600) return `${Math.floor(dt / 60)} min ago`;
  return `${Math.floor(dt / 3600)} h ago`;
}

/** Split a fact like "8 TOPS (ti.com/product/TDA4VM)" into its text and its source. */
export function splitFactSource(fact: string): { text: string; source: string | null } {
  const match = /^(.*?)\s*\(([^()]+)\)\s*$/.exec(fact);
  if (!match?.[1] || !match[2]) return { text: fact, source: null };
  return { text: match[1], source: match[2] };
}
