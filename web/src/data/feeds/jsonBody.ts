/**
 * The JSON in a fetched file, plain or gzip. The home's recordings are
 * served as deterministic gzip (`recordings/<file>.json.gz`, written by
 * vigil_wing_record) to stay inside the deployment's upload budget; the
 * browser inflates them with the standard DecompressionStream. Detection is
 * by the gzip magic bytes, not the name, so a host that already decoded the
 * transfer (Content-Encoding) still works.
 */

/** True when the bytes start with the gzip magic number (1f 8b). */
export function isGzip(bytes: Uint8Array): boolean {
  return bytes.length >= 2 && bytes[0] === 0x1f && bytes[1] === 0x8b;
}

/** Inflate gzip bytes to text. */
export async function gunzipText(bytes: Uint8Array<ArrayBuffer>): Promise<string> {
  const stream = new Blob([bytes]).stream().pipeThrough(new DecompressionStream('gzip'));
  return new Response(stream).text();
}

/** Bytes of a file as text, inflated when they are gzip. */
export async function bytesText(bytes: Uint8Array): Promise<string> {
  return isGzip(bytes) ? gunzipText(new Uint8Array(bytes)) : new TextDecoder().decode(bytes);
}

/** The response body as text, inflated when it is gzip. */
export async function bodyText(response: Response): Promise<string> {
  return bytesText(new Uint8Array(await response.arrayBuffer()));
}

/** The response body as parsed JSON, inflated when it is gzip. Throws on invalid JSON. */
export async function jsonBody(response: Response): Promise<unknown> {
  return JSON.parse(await bodyText(response)) as unknown;
}
