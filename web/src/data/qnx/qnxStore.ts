/**
 * The QNX evidence for React: fetched once (public/qnx/, published by
 * tools/web_evidence/sync.py), validated, mirrored into a store.
 */
import { useEffect } from 'react';
import { create } from 'zustand';
import { assetUrl } from '@/data/config';
import { loadJsonRecording, type FetchLike } from '@/data/feeds/loadRecording';
import { trackedFetch, trackParse } from '@/data/load/loadProgress';
import {
  parseCalls,
  parseClosedLoop,
  parseEvents,
  parseProcesses,
  parseSummary,
  type QnxEvidence,
} from './qnxEvidence';

export const QNX_DIR = 'qnx';

export type QnxStatus = 'idle' | 'loading' | 'ready' | 'error';

export async function loadQnxEvidence(
  url: (file: string) => string,
  fetchImpl?: FetchLike,
): Promise<QnxEvidence> {
  const load = <T>(file: string, parse: (d: unknown) => T) =>
    fetchImpl ? loadJsonRecording(url(file), parse, fetchImpl) : trackedJson(url(file), parse);
  const [summary, linuxIpc, processes, calls, events] = await Promise.all([
    load('summary.json', parseSummary),
    load('closed_loop_linux_ipc_report.json', (d) => parseClosedLoop(d)),
    load('processes.json', parseProcesses),
    load('calls.json', parseCalls),
    load('events.json', parseEvents),
  ]);
  return { summary, linuxIpc, processes, calls, events };
}

/**
 * One evidence file with real progress for the stage loader (data/load/loadProgress):
 * the bytes as they arrive, then the parse, then cleared.
 */
async function trackedJson<T>(url: string, parse: (d: unknown) => T): Promise<T> {
  const label = 'QNX evidence';
  const fetchTracked: FetchLike = async (input, init) => {
    const { response, bytes } = await trackedFetch(input, input, label, (u) => fetch(u, init));
    const body = new Uint8Array(bytes);
    return new Response(body, { status: response.status, statusText: response.statusText, headers: response.headers });
  };
  return trackParse(url, () => loadJsonRecording(url, parse, fetchTracked));
}

interface QnxState {
  status: QnxStatus;
  error: Error | null;
  evidence: QnxEvidence | null;
  load: () => void;
}

export const useQnxStore = create<QnxState>()((set, get) => ({
  status: 'idle',
  error: null,
  evidence: null,
  load: () => {
    const s = get().status;
    if (s === 'loading' || s === 'ready') return;
    set({ status: 'loading', error: null });
    loadQnxEvidence((file) => assetUrl(`${QNX_DIR}/${file}`)).then(
      (evidence) => set({ status: 'ready', evidence }),
      (error: unknown) =>
        set({ status: 'error', error: error instanceof Error ? error : new Error(String(error)) }),
    );
  },
}));

/** Load the QNX evidence (once) and return its state. */
export function useQnxEvidence(): Pick<QnxState, 'status' | 'error' | 'evidence'> {
  const status = useQnxStore((s) => s.status);
  const error = useQnxStore((s) => s.error);
  const evidence = useQnxStore((s) => s.evidence);
  useEffect(() => useQnxStore.getState().load(), []);
  return { status, error, evidence };
}
