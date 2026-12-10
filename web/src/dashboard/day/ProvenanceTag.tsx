/**
 * Where a number comes from, as a small chip under it (audit A-08): measured
 * in the simulation by product code, a design value, a scripted behaviour,
 * or the simulator's truth. The method and inputs open on hover. A number
 * whose file carries no tag shows none.
 */
import type { Provenance } from '@/data/contract';
import { provenanceDetail, provenanceLabel } from './provenance';
import styles from './ProvenanceTag.module.css';

export function ProvenanceTag({ provenance }: { provenance: Provenance | undefined }) {
  if (!provenance) return null;
  return (
    <span
      className={styles.tag}
      data-kind={provenance?.kind ?? 'untagged'}
      title={provenanceDetail(provenance)}
    >
      {provenanceLabel(provenance)}
    </span>
  );
}
