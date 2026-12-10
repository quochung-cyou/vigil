/**
 * Test fixture: a device GLB of the hardware CAD imported with Vite's `?inline` (a base64
 * data URL), decoded as the hardware store decodes it (cadGlb.ts).
 */
import type { Object3D } from 'three';
import { parseCadGlb } from './cadGlb';

/** The bytes of a base64 data URL. */
export function dataUrlBytes(url: string): ArrayBuffer {
  const comma = url.indexOf(',');
  if (!url.startsWith('data:') || comma < 0 || !url.slice(0, comma).endsWith(';base64')) {
    throw new Error('not a base64 data URL');
  }
  const bin = atob(url.slice(comma + 1));
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i += 1) out[i] = bin.charCodeAt(i);
  return out.buffer;
}

/** A device GLB imported with `?inline`, parsed into its scene. */
export function inlineGlb(url: string): Promise<Object3D> {
  return parseCadGlb(dataUrlBytes(url));
}
