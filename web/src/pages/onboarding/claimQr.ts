/**
 * A device label's QR code, as the factory prints it (vigil-cloud
 * factory.rs `FactoryDevice::qr_payload`). Two forms:
 *
 * - the pairing link `<origin>/#/pair?serial=…&code=…[&kind=…]`, which a
 *   phone's own camera opens straight into pairing (any origin is accepted:
 *   only the serial, the code and the kind are read);
 * - the older `vigil:claim?serial=…&code=…`.
 *
 * The claim code sits in the URL fragment, which browsers never send to a
 * server; it is single-use, and five wrong codes lock the device.
 */
import type { DeviceKind } from '@/data/contract';

export interface ClaimLabel {
  serial: string;
  code: string;
  /** What the label says the device is (the cloud checks it when claiming). */
  kind: DeviceKind | null;
}

/** The kinds a sticker can name: the devices paired on their own (radar and call receiver are parts of the room sensor). */
const KINDS: readonly DeviceKind[] = ['RoomNode', 'Robot', 'Gateway', 'Pendant'];

/** A sticker's serial, code and kind from query parameters (the pairing link's, or an app route's). */
export function labelFromParams(p: URLSearchParams): ClaimLabel | null {
  const serial = p.get('serial')?.trim().toUpperCase();
  const code = p.get('code')?.trim();
  const k = p.get('kind');
  const kind = KINDS.find((x) => x === k) ?? null;
  return serial && code ? { serial, code, kind } : null;
}

/** The query of a hash-routed link to `route` ("https://x/#/pair?a=1" → "a=1"), or null. */
function hashQuery(url: URL, route: string): string | null {
  const hash = url.hash.replace(/^#/, '');
  const q = hash.indexOf('?');
  const path = (q >= 0 ? hash.slice(0, q) : hash).replace(/\/+$/, '');
  if (path !== route) return null;
  return q >= 0 ? hash.slice(q + 1) : '';
}

export function parseClaimQr(text: string): ClaimLabel | null {
  const t = text.trim();
  const legacy = /^vigil:claim\?(.*)$/.exec(t);
  if (legacy) return labelFromParams(new URLSearchParams(legacy[1]));
  let url: URL;
  try {
    url = new URL(t);
  } catch {
    return null;
  }
  if (url.protocol !== 'https:' && url.protocol !== 'http:') return null;
  const query = hashQuery(url, '/pair');
  return query === null ? null : labelFromParams(new URLSearchParams(query));
}

/** The app path that pairs a device ("/pair?serial=…&code=…&kind=…"), for the hash router. */
export function pairPath(label: ClaimLabel): string {
  const p = new URLSearchParams({ serial: label.serial, code: label.code });
  if (label.kind) p.set('kind', label.kind);
  return `/pair?${p.toString()}`;
}
