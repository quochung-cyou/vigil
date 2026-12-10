/**
 * The names the System stage's parts and process blocks register under, so
 * flows, labels and the inspector find them, and the stage's display
 * constants the panels quote. Pure.
 */
import type { Anchor, ComputeId } from '@/data/system/systemModel';

export function processKey(computer: ComputeId, id: string): string {
  return `process:${computer}:${id}`;
}

/** A device-spec process nobody has built (a ghost above the die). */
export function plannedKey(computer: ComputeId, name: string): string {
  return `planned:${computer}:${name}`;
}

export function anchorKey(a: Anchor): string {
  return a.kind === 'part' ? `part:${a.device}:${a.part}` : processKey(a.computer, a.process);
}

/** Seconds on screen for one call's whole path (not to scale; the page says so) [D]. */
export const TRAVEL_S = 2.4;
/** Fast and slow round-trip colours of the call lights. */
export const FAST_COLOR = '#a493ff';
export const SLOW_COLOR = '#ffb04a';
