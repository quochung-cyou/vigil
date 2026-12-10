import type { HardwareExport } from '@/data/contract';
import { Panel } from '@/ui/Panel';
import { InfoHint } from '@/dashboard/devices/InfoHint';
import { bomRows, keyFact } from './bom';
import { shownDesignText } from './designText';
import styles from './BomList.module.css';

/** Bill of materials (vigil-hw): part, its key fact, and the datasheets behind its numbers. */
export function BomList({ hardware }: { hardware: HardwareExport }) {
  const rows = bomRows(hardware);
  return (
    <Panel title="Bill of materials">
      <ul className={styles.list}>
        {rows.map((row) => (
          <li key={row.key} className={styles.row}>
            <div className={styles.main}>
              <span className={styles.part}>{shownDesignText(row.line.prototype)}</span>
              <span className={styles.meta}>
                {row.line.subsystem} · {keyFact(row.line)}
              </span>
            </div>
            {row.status === 'unused' ? (
              <span className={styles.status} data-status={row.status}>
                not used
              </span>
            ) : null}
            <InfoHint label={`About ${row.line.subsystem}`}>
              <span className={styles.os}>{row.line.keySpec}</span>
              {row.sources.map((d) => (
                <span key={d.id} className={styles.source}>
                  {d.url ? (
                    <a href={d.url} target="_blank" rel="noreferrer">
                      {d.title}
                    </a>
                  ) : (
                    d.title
                  )}
                  {` · ${d.document}`}
                </span>
              ))}
            </InfoHint>
          </li>
        ))}
      </ul>
    </Panel>
  );
}
