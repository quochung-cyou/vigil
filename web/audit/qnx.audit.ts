/** The System page's claims over the shipped QNX evidence. */
import { describe, expect, it } from 'vitest';
import type { Recording } from '@/data/contract';
import { crossOsChecks, observedRequests, productProcesses } from '@/data/qnx/qnxDerive';
import { loadQnxEvidence } from '@/data/qnx/qnxStore';
import { jsonAsset } from '@/test/fixtures';
import hilInputUrl from '../../fixtures/recordings/hil/night_bed_exit.json.gz?inline';
import { diskFetch } from './publicData';

const evidence = loadQnxEvidence((file) => `qnx/${file}`, diskFetch);

describe('System page over the shipped QNX evidence', () => {
  it('[D-02] no product process is shown as running on QNX unless the run carried its request', async () => {
    const e = await evidence;
    // The devices of the night the HIL replayed: the evidence's pinned input.
    const night = await jsonAsset<Recording>(hilInputUrl);
    const observed = observedRequests(e);
    const claimed = productProcesses(e, night.devices)
      .filter((p) => p.runsIn && p.request && !observed.has(p.request))
      .map((p) => `${p.deviceId}:${p.name}`);
    expect(claimed).toEqual([]);
  });

  it('[D-06] the open loop says its input was true states replayed', async () => {
    const open = crossOsChecks(await evidence).find((c) => c.id === 'open-loop');
    expect(open?.compares).toMatch(/true states replayed/);
  });

  it('[D-07] a closed loop over part of the night says which part', async () => {
    const e = await evidence;
    const ipc = crossOsChecks(e).find((c) => c.id === 'closed-loop-linux-ipc');
    expect(ipc?.compares).toContain(`first ${e.linuxIpc.durationS} s`);
  });
});
