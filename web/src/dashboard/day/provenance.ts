/** Wording for where a number comes from (`Provenance` from the contract). */
import type { Provenance, ProvenanceKind } from '@/data/contract';

const LABEL: Record<ProvenanceKind, string> = {
  'measured-in-sim': 'measured in sim',
  design: 'design value',
  scripted: 'scripted',
  truth: 'simulator truth',
};

export function provenanceLabel(p: Provenance | undefined): string {
  return p ? LABEL[p.kind] : 'untagged';
}

export function provenanceDetail(p: Provenance | undefined): string {
  if (!p) return 'This day file predates provenance tags; see the notes for what each part is.';
  const notes = p.notes.length ? ` ${p.notes.join(' ')}` : '';
  return `${p.method}.${notes}`;
}
