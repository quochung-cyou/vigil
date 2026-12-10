import type { BuildState, HardwareExport } from '@/data/contract';
import { Panel } from '@/ui/Panel';
import { InfoHint } from '@/dashboard/devices/InfoHint';
import styles from './HardwarePanels.module.css';

const LABEL: Record<BuildState, string> = {
  Built: 'code built',
  Simulated: 'simulated',
  Planned: 'in design',
};

/**
 * Every designed component (PLAN §16, the BOM, the ceiling node) and how far
 * its code is built ("code built": a product-code path exists; no hardware is
 * built; "in design": designed, no code path yet). The state is derived from
 * the repository paths present when the export was written, not typed by hand.
 */
export function DesignInventory({
  hardware,
  only,
}: {
  hardware: HardwareExport;
  only?: readonly BuildState[];
}) {
  const items = hardware.inventory.filter((i) => !only || only.includes(i.state));
  return (
    <Panel title={`Design inventory · ${items.length} components`}>
      <ul className={styles.list}>
        {items.map((i) => (
          <li key={i.component} className={styles.item}>
            <span className={styles.name}>{i.component}</span>
            <span className={styles.state} data-state={i.state}>
              {LABEL[i.state]}
            </span>
            <InfoHint label={`Where ${i.component} stands`}>
              <span className={styles.detail}>{`${i.device} · ${i.designRef}`}</span>
              {i.evidence.map((e) => (
                <span key={e} className={styles.detail}>
                  {e}
                </span>
              ))}
            </InfoHint>
          </li>
        ))}
      </ul>
    </Panel>
  );
}
