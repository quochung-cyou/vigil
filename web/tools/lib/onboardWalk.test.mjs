import zxing from '@zxing/library';
import { describe, expect, it } from 'vitest';
import { createPrivateKey, createPublicKey, diffieHellman } from 'node:crypto';
import {
  pairingLink,
  parseFactory,
  parseSurvey,
  qrPixels,
  qrY4m,
  siteKeypair,
  stageWords,
} from './onboardWalk.mjs';

const FACTORY = `serial         VGW-T0001
claim code     3FT1-9GMJ-Y64Z-DHAZ
label QR       vigil:claim?serial=VGW-T0001&code=3FT1-9GMJ-Y64Z-DHAZ
factory secret abc123  (write to the device's secure storage; shown once)
serial         VRB-T0001
claim code     BZJ3-H88K-KEVE-YRRR
label QR       https://x.example/#/pair?serial=VRB-T0001&code=BZJ3-H88K-KEVE-YRRR&kind=Robot
`;

describe('onboarding walkthrough helpers', () => {
  it('reads the labels vigil_cloud factory prints', () => {
    expect(parseFactory(FACTORY)).toEqual([
      {
        serial: 'VGW-T0001',
        code: '3FT1-9GMJ-Y64Z-DHAZ',
        qr: 'vigil:claim?serial=VGW-T0001&code=3FT1-9GMJ-Y64Z-DHAZ',
        secret: 'abc123',
      },
      {
        serial: 'VRB-T0001',
        code: 'BZJ3-H88K-KEVE-YRRR',
        qr: 'https://x.example/#/pair?serial=VRB-T0001&code=BZJ3-H88K-KEVE-YRRR&kind=Robot',
        secret: null,
      },
    ]);
  });

  it('writes the pairing link in the factory’s order', () => {
    expect(
      pairingLink('http://localhost:4173/', {
        serial: 'VRN-D0001',
        code: 'ABCD-EFGH-JKMN-PQRS',
        kind: 'RoomNode',
      }),
    ).toBe('http://localhost:4173/#/pair?serial=VRN-D0001&code=ABCD-EFGH-JKMN-PQRS&kind=RoomNode');
  });

  it('reads a room node’s survey as the cloud checks it, and refuses a bad one', () => {
    const design = {
      position: [4.38, 0.12, 2.36],
      headingDeg: 135,
      toleranceCm: 2,
      surveyedBy: 'Installer',
    };
    expect(parseSurvey(JSON.stringify(design))).toEqual(design);
    for (const bad of [
      { ...design, position: [4.38, 0.12] },
      { ...design, position: [4.38, 0.12, -0.1] },
      { ...design, position: [4.38, '0.12', 2.36] },
      { ...design, headingDeg: null },
      { ...design, toleranceCm: 0 },
      { ...design, surveyedBy: '  ' },
      { ...design, surveyedBy: 'x'.repeat(81) },
      { ...design, heading: 135 },
      [design],
    ])
      expect(() => parseSurvey(JSON.stringify(bad)), JSON.stringify(bad)).toThrow();
    expect(() => parseSurvey('{position: [1, 2, 3]}')).toThrow();
  });

  it('tells a ready 3D stage from a stuck or remounting one, in words', () => {
    const base = { label: 'Room 1', unready: 0, mounts: 1, contextLost: false };
    expect(stageWords({ ...base, ready: true, readyAfterS: 12.34, fps: 3.64 })).toBe(
      '“Room 1”: ready 12.3 s after mounting (3.6 frames/s)',
    );
    expect(
      stageWords({ ...base, ready: false, ageS: 180, unready: 2, mounts: 3, contextLost: true }),
    ).toBe(
      '“Room 1”: NOT ready 180.0 s after mounting, WebGL context lost; flipped back from ready 2×; 3 stages of this label mounted on the page',
    );
    expect(stageWords({ ...base, ready: false, ageS: null })).toBe(
      '“Room 1”: NOT ready ? s after mounting',
    );
  });

  it('draws a QR code that ZXing reads back, inside a well-formed Y4M video', () => {
    const text = 'http://localhost:4173/#/pair?serial=VGW-T0001&code=3FT1&kind=Gateway';
    const size = 300;
    const px = qrPixels(text, size);
    const lum = new Uint8ClampedArray(px.length);
    px.forEach((v, i) => (lum[i] = v ? 0 : 255));
    const src = new zxing.RGBLuminanceSource(lum, size, size);
    const read = new zxing.QRCodeReader().decode(
      new zxing.BinaryBitmap(new zxing.HybridBinarizer(src)),
    );
    expect(read.getText()).toBe(text);

    const video = qrY4m(text, { w: 320, h: 240, size: 200, frames: 2 });
    const header = 'YUV4MPEG2 W320 H240 F10:1 Ip A1:1 C420jpeg\n';
    expect(video.subarray(0, header.length).toString('ascii')).toBe(header);
    expect(video.length).toBe(header.length + 2 * (6 + 320 * 240 * 1.5));
  });

  it('makes X25519 site-link keys whose halves belong together', () => {
    const a = siteKeypair();
    const b = siteKeypair();
    expect(a.private).toMatch(/^[0-9a-f]{64}$/);
    expect(a.public).toMatch(/^[0-9a-f]{64}$/);
    const jwk = (k, pub) => ({
      kty: 'OKP',
      crv: 'X25519',
      x: Buffer.from(pub, 'hex').toString('base64url'),
      ...(k ? { d: Buffer.from(k, 'hex').toString('base64url') } : {}),
    });
    const ab = diffieHellman({
      privateKey: createPrivateKey({ key: jwk(a.private, a.public), format: 'jwk' }),
      publicKey: createPublicKey({ key: jwk(null, b.public), format: 'jwk' }),
    });
    const ba = diffieHellman({
      privateKey: createPrivateKey({ key: jwk(b.private, b.public), format: 'jwk' }),
      publicKey: createPublicKey({ key: jwk(null, a.public), format: 'jwk' }),
    });
    expect(ab.equals(ba)).toBe(true);
  });
});
