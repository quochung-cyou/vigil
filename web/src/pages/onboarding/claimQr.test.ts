import { describe, expect, it } from 'vitest';
import { pairPath, parseClaimQr } from './claimQr';

describe('device label QR', () => {
  it('reads the older vigil:claim payload', () => {
    expect(parseClaimQr('vigil:claim?serial=VRN-D0001&code=AB12-CD34-EF56-GH78')).toEqual({
      serial: 'VRN-D0001',
      code: 'AB12-CD34-EF56-GH78',
      kind: null,
    });
  });

  it('reads the factory’s pinned label (vigil-cloud factory.rs test vector)', () => {
    expect(
      parseClaimQr(
        'https://vigil-care-blue.vercel.app/#/pair?serial=VRN-D0001&code=ABCD-EFGH-JKMN-PQRS&kind=RoomNode',
      ),
    ).toEqual({ serial: 'VRN-D0001', code: 'ABCD-EFGH-JKMN-PQRS', kind: 'RoomNode' });
  });

  it('reads the pairing link from any origin, with or without the kind', () => {
    expect(
      parseClaimQr(
        'https://vigil-care-blue.vercel.app/#/pair?serial=VRB-0042&code=AB12-CD34-EF56-GH78&kind=Robot',
      ),
    ).toEqual({ serial: 'VRB-0042', code: 'AB12-CD34-EF56-GH78', kind: 'Robot' });
    expect(parseClaimQr('http://127.0.0.1:4173/#/pair/?serial=vgw-1&code=X')).toEqual({
      serial: 'VGW-1',
      code: 'X',
      kind: null,
    });
    // An unknown kind is ignored, not trusted.
    expect(
      parseClaimQr('https://a.example/#/pair?serial=S-1&code=C&kind=Toaster')?.kind,
    ).toBeNull();
  });

  it('refuses anything that is not a Vigil label', () => {
    expect(parseClaimQr('VRN-D0001')).toBeNull();
    expect(parseClaimQr('https://example.com/pair?serial=S-1&code=C')).toBeNull();
    expect(parseClaimQr('https://a.example/#/onboarding?serial=S-1&code=C')).toBeNull();
    expect(parseClaimQr('https://a.example/#/pair?serial=S-1')).toBeNull();
    expect(parseClaimQr('javascript:alert(1)#/pair?serial=S-1&code=C')).toBeNull();
  });

  it('round-trips through the app path', () => {
    const label = { serial: 'VRN-7', code: 'AB 12', kind: 'RoomNode' as const };
    expect(parseClaimQr(`https://x.example/#${pairPath(label)}`)).toEqual(label);
  });
});
