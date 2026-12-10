/**
 * Where each product component stands, from two sources and no hand list:
 *  - ran on QNX: the recorded QNX run had its process (processes.json) or
 *    carried its request (calls.json);
 *  - built, run on Linux only: the README's status table lists its crate
 *    with a status that starts "built" (tests, the in-process product, the
 *    Linux IPC closed loop), but no QNX run has it;
 *  - planned: no crate builds it, or its README row does not say built.
 * The README rows and the workspace's binaries come from the build
 * (virtual:component-status, web/vite/componentStatus.ts). Pure.
 */

export type ComponentState = 'qnx' | 'linux' | 'planned';

export interface StatusRow {
  area: string;
  status: string;
  crates: string[];
}

export interface StatusSource {
  rows: readonly StatusRow[];
  /** Binary → crate. */
  binaries: Readonly<Record<string, string>>;
  crates: readonly string[];
}

/** Each state in the words the System page shows: what was run where, or that it is in the device design. */
export const STATE_TEXT: Record<ComponentState, string> = {
  qnx: 'Ran on QNX 8.0 (QEMU)',
  linux: 'Runs on Linux',
  planned: 'In design',
};

/** The crate a process name stands for: the crate of that name, else the crate that builds that binary. */
export function crateOf(name: string, s: StatusSource): string | null {
  if (s.crates.includes(name)) return name;
  return s.binaries[name] ?? null;
}

/** The README row that lists a crate, or null. */
export function statusRow(crate: string, s: StatusSource): StatusRow | null {
  return s.rows.find((r) => r.crates.includes(crate)) ?? null;
}

export interface StateOf {
  state: ComponentState;
  crate: string | null;
  /** The README status text, when a row lists the crate. */
  status: string | null;
}

export function componentState(name: string, ranOnQnx: boolean, s: StatusSource): StateOf {
  const crate = crateOf(name, s);
  const row = crate ? statusRow(crate, s) : null;
  if (ranOnQnx) return { state: 'qnx', crate, status: row?.status ?? null };
  const built = crate !== null && row !== null && /^built\b/i.test(row.status);
  return { state: built ? 'linux' : 'planned', crate, status: row?.status ?? null };
}
