import type { HardwareExport, HwNumber, SafetyScenario } from '@/data/contract';
import { formatNumber } from '@/lib/format';
import { Panel } from '@/ui/Panel';
import { InfoHint } from '@/dashboard/devices/InfoHint';
import { TAG_LABEL } from './bom';
import styles from './HardwarePanels.module.css';

const allPass = (s: { rules: readonly { pass: boolean }[] }) => s.rules.every((r) => r.pass);

function show(n: HwNumber): string {
  return `${formatNumber(n.value, Math.abs(n.value) >= 100 ? 0 : Math.abs(n.value) >= 10 ? 1 : 2)} ${n.unit}`.trim();
}

/** The scenario's headline result: its first measured number. */
function headline(s: SafetyScenario): string {
  const n = s.results[0];
  return n ? show(n) : '';
}

/**
 * The safety controller's scripted scenarios (vigil_safety_check), the
 * design checks and the MuJoCo contact checks: green when every rule
 * passes, each with its measured numbers on hover.
 */
export function SafetyChecks({ hardware }: { hardware: HardwareExport }) {
  const { safety, checks, mujoco } = hardware;
  const passed = safety.scenarios.filter(allPass).length;
  return (
    <Panel
      title="Safety controller"
      aside={
        <InfoHint label="About the safety controller">
          <span className={styles.detail}>
            {`${safety.controller}, ${formatNumber(safety.tickHz, 0)} Hz. It alone enables motor torque; the main computer only requests motion. Scenarios run the controller logic and the simulated robot body with its bumper, cliff ToF sensors, e-stop contacts, clutch switch, encoders and battery.`}
          </span>
          {safety.limits.map((l) => (
            <span
              key={l.label}
              className={styles.detail}
            >{`${l.label}: ${show(l)} (${TAG_LABEL[l.tag]})`}</span>
          ))}
        </InfoHint>
      }
    >
      <ul
        className={`${styles.list} ${styles.section}`}
        aria-label={`${passed} of ${safety.scenarios.length} safety scenarios pass`}
      >
        {safety.scenarios.map((s) => (
          <li key={s.name} className={styles.item}>
            <span
              className={allPass(s) ? styles.pass : styles.fail}
              aria-label={allPass(s) ? 'pass' : 'fail'}
            />
            <span className={styles.name}>{s.name}</span>
            <span className={styles.key}>{headline(s)}</span>
            <InfoHint label={`Results of ${s.name}`}>
              <span className={styles.detail}>{s.description}</span>
              {s.results.map((r) => (
                <span
                  key={r.label}
                  className={styles.detail}
                >{`${r.label}: ${show(r)} · ${TAG_LABEL[r.tag]}`}</span>
              ))}
              {s.rules.map((r) => (
                <span
                  key={r.rule}
                  className={styles.detail}
                >{`${r.pass ? '✓' : '✗'} ${r.rule}`}</span>
              ))}
            </InfoHint>
          </li>
        ))}
      </ul>
      <ul className={`${styles.list} ${styles.section}`} aria-label="Design checks">
        {checks.map((c) => (
          <li key={c.name} className={styles.item}>
            <span
              className={c.pass ? styles.pass : styles.fail}
              aria-label={c.pass ? 'pass' : 'fail'}
            />
            <span className={styles.name}>{c.name}</span>
            <span className={styles.key}>{show(c.value)}</span>
            <InfoHint label={`Rule for ${c.name}`}>
              <span
                className={styles.detail}
              >{`${c.value.label}: ${show(c.value)} (${TAG_LABEL[c.value.tag]})`}</span>
              <span className={styles.detail}>{`Rule: ${c.rule}`}</span>
            </InfoHint>
          </li>
        ))}
      </ul>
      <ul
        className={`${styles.list} ${styles.section}`}
        aria-label={`MuJoCo ${mujoco.mujocoVersion} contact checks`}
      >
        {mujoco.rules.map((r) => (
          <li key={r.rule} className={styles.item}>
            <span
              className={r.pass ? styles.pass : styles.fail}
              aria-label={r.pass ? 'pass' : 'fail'}
            />
            <span className={styles.name}>{r.rule}</span>
            <span className={styles.key}>MuJoCo</span>
          </li>
        ))}
      </ul>
    </Panel>
  );
}
