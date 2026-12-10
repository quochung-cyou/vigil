/**
 * The site's published humans (public/humans, gltfpack'd: quantized and
 * interleaved), loaded in a node test as the site's GLTFLoader loads them.
 * Textures are left out (no image decoder in the test), which only changes
 * which body samples an alpha mask would drop. Shared by the tests that build
 * figures from the real files (skeletonPacked, pointsOnFigures).
 */
import { GLTFLoader } from 'three/examples/jsm/loaders/GLTFLoader.js';
import { MeshoptDecoder } from 'three/examples/jsm/libs/meshopt_decoder.module.js';
import { dataUrlBytes } from '@/data/hardware/cadGlb.fixture';
import type { LoadedLod } from '@/scene/people/human/humanAssets';
import { HUMANS, LODS, type CharacterId, type Lod } from '@/scene/people/human/humanManifest';

/** The published humans as base64 data URLs, loaded on demand. */
const FILES = import.meta.glob<string>('../../../../public/humans/*.glb', {
  query: '?inline',
  import: 'default',
});

const GLB_MAGIC = 0x46546c67;
const JSON_CHUNK = 0x4e4f534a;

/** A GLB without its images, textures and texture references (the test has no image decoder). */
export function withoutTextures(glb: ArrayBuffer): ArrayBuffer {
  const view = new DataView(glb);
  if (view.getUint32(0, true) !== GLB_MAGIC) throw new Error('not a GLB');
  const jsonLength = view.getUint32(12, true);
  const json = JSON.parse(new TextDecoder().decode(new Uint8Array(glb, 20, jsonLength))) as Record<
    string,
    unknown
  >;
  delete json.images;
  delete json.textures;
  delete json.samplers;
  const strip = (o: unknown): void => {
    if (!o || typeof o !== 'object') return;
    for (const [k, v] of Object.entries(o)) {
      if (k.endsWith('Texture')) delete (o as Record<string, unknown>)[k];
      else strip(v);
    }
  };
  strip(json.materials);
  const text = new TextEncoder().encode(JSON.stringify(json));
  const padded = text.length + ((4 - (text.length % 4)) % 4);
  const rest = new Uint8Array(glb, 20 + jsonLength);
  const out = new Uint8Array(20 + padded + rest.length);
  const head = new DataView(out.buffer);
  head.setUint32(0, GLB_MAGIC, true);
  head.setUint32(4, 2, true);
  head.setUint32(8, out.length, true);
  head.setUint32(12, padded, true);
  head.setUint32(16, JSON_CHUNK, true);
  out.fill(0x20, 20, 20 + padded);
  out.set(text, 20);
  out.set(rest, 20 + padded);
  return out.buffer;
}

/** A character's published files at `lods` (all three by default), parsed as the site parses them. */
export async function loadLevels(
  character: CharacterId,
  lods: readonly Lod[] = LODS,
): Promise<LoadedLod[]> {
  await MeshoptDecoder.ready;
  const loader = new GLTFLoader().setMeshoptDecoder(MeshoptDecoder);
  return Promise.all(
    lods.map(async (lod) => {
      const load = FILES[`../../../../public/humans/${HUMANS[character].file[lod]}`];
      if (!load) throw new Error(`${character} ${lod}: no file in public/humans`);
      const g = await loader.parseAsync(withoutTextures(dataUrlBytes(await load())), '');
      return { lod, scene: g.scene, clips: g.animations };
    }),
  );
}
