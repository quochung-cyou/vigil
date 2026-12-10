/**
 * The devices beside the room node's processes, every figure from public/devices/:
 * one "Radio and audio" section (the E-Call pendant's reach over the wing as a heat map with
 * its delivery table, both from the maps solved for the wing's interior doors open and closed,
 * each cell the worse of the two; the bedroom's reverberation per band, the two speech paths
 * as rays) and the supervisor's process plan.
 *
 * Exported for the System page: `<DevicesPanels />` loads its own data.
 */
import type { DevicesEvidence } from '@/data/devices/devicesEvidence';
import { useDevicesEvidence } from '@/data/devices/devicesStore';
import { Panel } from '@/ui/Panel';
import styles from '../system.module.css';
import { BedroomAcousticsView } from './BedroomAcousticsView';
import own from './devices.module.css';
import { EcallDelivery } from './EcallDelivery';
import { EcallReachView } from './EcallReachView';
import { Rt60ChartFor } from './Rt60Chart';

function RadioAudioPanel({ evidence }: { evidence: DevicesEvidence }) {
  return (
    <Panel title="Radio and audio">
      <div className={own.section}>
        <h3 className={own.subhead}>E-Call pendant reach</h3>
        <EcallReachView />
        <EcallDelivery coverage={evidence.coverage} doors={evidence.field.meta.interiorDoors} />
        <h3 className={own.subhead}>Two-way audio, bedroom</h3>
        <Rt60ChartFor acoustics={evidence.acoustics} />
        <BedroomAcousticsView />
      </div>
    </Panel>
  );
}

function SupervisorPanel({ evidence }: { evidence: DevicesEvidence }) {
  const procs = [...evidence.supervisor].sort((x, y) => y.priority - x.priority);
  return (
    <Panel title="Supervisor plan, room node">
      <table className={styles.table}>
        <thead>
          <tr>
            <th>Process</th>
            <th>Priority</th>
            <th>CPUs</th>
            <th>Restart</th>
          </tr>
        </thead>
        <tbody>
          {procs.map((p) => (
            <tr key={p.name} title={p.rationale}>
              <td>{p.name}</td>
              <td>
                {p.priority} {p.policy.toUpperCase()}
              </td>
              <td>{p.cpus.length ? p.cpus.join(', ') : 'any'}</td>
              <td>{p.critical ? 'always' : 'budgeted'}</td>
            </tr>
          ))}
        </tbody>
      </table>
      <p className={styles.caption}>
        The supervisor starts each process with QNX <code>on -p</code> at these priorities and checks
        its liveness over message passing. The plan is tested on Linux.
      </p>
    </Panel>
  );
}

export function DevicesPanels() {
  const { status, error, evidence } = useDevicesEvidence();
  if (status === 'error')
    return <Panel title="Devices">Device results could not be loaded: {error?.message}</Panel>;
  if (!evidence) return null;
  return (
    <>
      <RadioAudioPanel evidence={evidence} />
      <SupervisorPanel evidence={evidence} />
    </>
  );
}
