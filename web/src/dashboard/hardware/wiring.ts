/**
 * The robot's wiring, exactly as vigil-hw specifies it (hardware export
 * `wiring`): every node, every power and data link with its bus, and the
 * wiring rules. Nothing is inferred here.
 */
import type { WiringLinkView, WiringNodeView, WiringView } from '@/data/contract';

export type WiringKind = 'power' | 'external' | 'compute' | 'safety' | 'sensor' | 'actuator';

/** Row bands, top to bottom: supply, brains, inputs, outputs. */
export const BANDS: readonly (readonly WiringKind[])[] = [
  ['power', 'external'],
  ['compute', 'safety'],
  ['sensor'],
  ['actuator'],
];

export function bandOf(node: WiringNodeView): number {
  const i = BANDS.findIndex((band) => band.includes(node.kind as WiringKind));
  return i < 0 ? BANDS.length - 1 : i;
}

/** Links touching a node, for highlighting. */
export function linksOf(view: WiringView, id: string): WiringLinkView[] {
  return view.links.filter((l) => l.from === id || l.to === id);
}

/** Every link must join two known nodes (the export is checked in Rust too). */
export function danglingLinks(view: WiringView): WiringLinkView[] {
  const ids = new Set(view.nodes.map((n) => n.id));
  return view.links.filter((l) => !ids.has(l.from) || !ids.has(l.to));
}
