/**
 * The device results for React: fetched once from public/devices/ (published by
 * tools/devices/sync_web.py), validated, mirrored into a store.
 */
import { useEffect } from 'react';
import { create } from 'zustand';
import { assetUrl } from '@/data/config';
import { loadJsonRecording, type FetchLike } from '@/data/feeds/loadRecording';
import { invalid } from '@/data/feeds/jsonChecks';
import {
  decodeField,
  parseAcoustics,
  parseCoverage,
  parseFieldMeta,
  parseSupervisorPlan,
  type DevicesEvidence,
  type EcallField,
} from './devicesEvidence';

export const DEVICES_DIR = 'devices';

async function sha256Hex(bytes: Uint8Array<ArrayBuffer>): Promise<string> {
  const digest = await crypto.subtle.digest('SHA-256', bytes);
  return Array.from(new Uint8Array(digest), (b) => b.toString(16).padStart(2, '0')).join('');
}

/** The downsampled E-Call field: metadata, then the binary, checked against the metadata's sha256. */
export async function loadField(
  url: (file: string) => string,
  fetchImpl: FetchLike = (input, init) => fetch(input, init),
): Promise<EcallField> {
  const meta = await loadJsonRecording(url('ecall_field.json'), parseFieldMeta, fetchImpl);
  const res = await fetchImpl(url('ecall_field.bin'));
  if (!res.ok) throw invalid(`ecall_field.bin: HTTP ${res.status}`);
  const bytes = new Uint8Array(await res.arrayBuffer());
  if ((await sha256Hex(bytes)) !== meta.binSha256)
    throw invalid('ecall_field.bin does not match the sha256 in ecall_field.json');
  return decodeField(meta, bytes);
}

export async function loadDevicesEvidence(
  url: (file: string) => string,
  fetchImpl?: FetchLike,
): Promise<DevicesEvidence> {
  const [coverage, acoustics, supervisor, field] = await Promise.all([
    loadJsonRecording(url('ecall_coverage.json'), parseCoverage, fetchImpl),
    loadJsonRecording(url('bedroom_acoustics.json'), parseAcoustics, fetchImpl),
    loadJsonRecording(url('supervisor_rcu.json'), parseSupervisorPlan, fetchImpl),
    loadField(url, fetchImpl),
  ]);
  return { coverage, acoustics, supervisor, field };
}

type Status = 'idle' | 'loading' | 'ready' | 'error';

interface DevicesState {
  status: Status;
  error: Error | null;
  evidence: DevicesEvidence | null;
  load: () => void;
}

export const useDevicesStore = create<DevicesState>()((set, get) => ({
  status: 'idle',
  error: null,
  evidence: null,
  load: () => {
    const s = get().status;
    if (s === 'loading' || s === 'ready') return;
    set({ status: 'loading', error: null });
    loadDevicesEvidence((file) => assetUrl(`${DEVICES_DIR}/${file}`)).then(
      (evidence) => set({ status: 'ready', evidence }),
      (error: unknown) =>
        set({ status: 'error', error: error instanceof Error ? error : new Error(String(error)) }),
    );
  },
}));

/** Load the device results (once) and return their state. */
export function useDevicesEvidence(): Pick<DevicesState, 'status' | 'error' | 'evidence'> {
  const status = useDevicesStore((s) => s.status);
  const error = useDevicesStore((s) => s.error);
  const evidence = useDevicesStore((s) => s.evidence);
  useEffect(() => useDevicesStore.getState().load(), []);
  return { status, error, evidence };
}
