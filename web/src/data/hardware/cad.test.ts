import { describe, expect, it } from 'vitest';
import { Mesh, type Object3D } from 'three';
import { parseAssembly } from './assembly';
import { CadError, cadPath, checkCadChain, parseCadManifest, supplyLabel } from './cad';
import { parseCadGlb } from './cadGlb';
import { sha256Hex, sha256HexBytes } from './hardwareExport';
import { loadInside } from './hardwareStore';
import { dataUrlBytes } from './cadGlb.fixture';
import assemblyText from '../../../public/hardware/assembly.json?raw';
import cadText from '../../../public/hardware/cad/manifest.json?raw';
import hardwareManifestText from '../../../public/hardware/manifest.json?raw';
import robotGlbUrl from '../../../public/hardware/cad/robot.glb?inline';

const assembly = parseAssembly(JSON.parse(assemblyText));
const cad = parseCadManifest(JSON.parse(cadText));


describe('the published CAD', () => {
  it('is built from exactly the published assembly', async () => {
    expect(() => checkCadChain(cad, 'f'.repeat(64))).toThrow(CadError);
    checkCadChain(cad, await sha256Hex(assemblyText));
  });

  it('has a GLB per device and a STEP and STL per part', () => {
    for (const d of assembly.devices) {
      const dev = cad.devices[d.id];
      expect(dev, d.id).toBeDefined();
      for (const p of d.parts) {
        const c = dev?.parts[p.id];
        expect(c, `${d.id}/${p.id}`).toBeDefined();
        expect(c?.step.bytes).toBeGreaterThan(0);
        // STL only for the parts we make; STEP for every part.
        expect(Boolean(c?.stl), `${d.id}/${p.id} STL`).toBe(p.supply.type === 'made');
        // The downloads are published on the site, beside the device's GLB.
        expect(cadPath(c?.step.file ?? '')).toBe(`hardware/cad/${d.id}/${p.id}.step`);
        if (c?.stl) expect(cadPath(c.stl.file)).toBe(`hardware/cad/${d.id}/${p.id}.stl`);
      }
      expect(cadPath(dev?.glb.file ?? '')).toBe(`hardware/cad/${d.id}.glb`);
    }
  });

  it('records a print check for every printed part', () => {
    for (const d of assembly.devices) {
      for (const p of d.parts) {
        const printed = p.supply.type === 'made' && p.supply.process.type === 'print';
        const check = cad.devices[d.id]?.parts[p.id]?.print;
        expect(Boolean(check), `${d.id}/${p.id}`).toBe(printed);
        if (check) expect(cad.printProfiles[check.profile]).toBeDefined();
      }
    }
  });

  it('decodes the robot GLB with a node per part', async () => {
    const bytes = dataUrlBytes(robotGlbUrl);
    expect(await sha256HexBytes(bytes)).toBe(cad.devices.robot?.glb.sha256);
    const scene = await parseCadGlb(bytes);
    const robot = assembly.devices.find((d) => d.id === 'robot');
    for (const p of robot?.parts ?? []) {
      const node = scene.getObjectByName(p.id);
      expect(node, p.id).toBeDefined();
      let meshes = 0;
      node?.traverse((o) => {
        if (o instanceof Mesh) meshes += 1;
      });
      expect(meshes, p.id).toBeGreaterThan(0);
    }
  });

  it('says how a part is supplied', () => {
    expect(supplyLabel({ type: 'bought', drawing: 'x' })).toBe('bought');
    expect(
      supplyLabel({
        type: 'made',
        process: { type: 'laserCut', material: 'steel', thicknessM: 0.006 },
      }),
    ).toBe('laser-cut · steel 6.0 mm');
  });
});

describe('loadInside', () => {
  const files: Record<string, string> = {
    'hardware/manifest.json': hardwareManifestText,
    'hardware/assembly.json': assemblyText,
    'hardware/cad/manifest.json': cadText,
  };
  const get = (url: string) => {
    const text = files[url];
    return text === undefined ? Promise.reject(new Error(url)) : Promise.resolve(text);
  };
  const fakeScene = { name: 'scene' } as unknown as Object3D;

  it('refuses a GLB whose bytes differ from the CAD manifest', async () => {
    const wrong = new Uint8Array([1, 2, 3]).buffer;
    await expect(
      loadInside(
        (p) => p,
        get,
        () => Promise.resolve(wrong),
        () => Promise.resolve(fakeScene),
      ),
    ).rejects.toThrow(CadError);
  });

  it('refuses CAD built from another assembly', async () => {
    const stale = JSON.stringify({
      ...JSON.parse(cadText),
      input: { ...cad.input, sha256: '0'.repeat(64) },
    });
    const getStale = (url: string) =>
      url === 'hardware/cad/manifest.json' ? Promise.resolve(stale) : get(url);
    await expect(
      loadInside(
        (p) => p,
        getStale,
        () => Promise.reject(new Error('not reached')),
        () => Promise.resolve(fakeScene),
      ),
    ).rejects.toThrow(/built from assembly.json/);
  });
});
