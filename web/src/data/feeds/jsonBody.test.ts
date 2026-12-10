import { describe, expect, it } from 'vitest';
import { bodyText, isGzip, jsonBody } from './jsonBody';

async function gzip(text: string): Promise<Uint8Array<ArrayBuffer>> {
  const stream = new Blob([text]).stream().pipeThrough(new CompressionStream('gzip'));
  return new Uint8Array(await new Response(stream).arrayBuffer());
}

describe('jsonBody', () => {
  it('reads plain JSON', async () => {
    const r = new Response('{"a":[1,2]}');
    expect(await jsonBody(r)).toEqual({ a: [1, 2] });
  });

  it('inflates gzip JSON by its magic bytes', async () => {
    const gz = await gzip('{"night":"wing","n":8}');
    expect(isGzip(gz)).toBe(true);
    expect(await jsonBody(new Response(gz))).toEqual({ night: 'wing', n: 8 });
  });

  it('leaves text that only looks short alone', async () => {
    expect(isGzip(new Uint8Array([0x1f]))).toBe(false);
    expect(await bodyText(new Response('x'))).toBe('x');
  });

  it('rejects text that is not JSON', async () => {
    await expect(jsonBody(new Response('<html>'))).rejects.toThrow();
  });
});
