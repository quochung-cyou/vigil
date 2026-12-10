/**
 * Parsing a device GLB of the hardware CAD: meshopt-compressed and quantised
 * (gltfpack). Uses three-stdlib's loader and decoder, the same code drei
 * loads every other GLB with, and fetches nothing beyond the file itself.
 * Imported on demand, so only the Hardware page loads it.
 */
import type { Object3D } from 'three';
import { GLTFLoader, MeshoptDecoder } from 'three-stdlib';

type Decoder = ReturnType<typeof MeshoptDecoder>;
let decoder: Decoder | null = null;

export async function parseCadGlb(buffer: ArrayBuffer): Promise<Object3D> {
  decoder ??= MeshoptDecoder();
  if (!('ready' in decoder)) {
    throw new Error('this browser has no WebAssembly, which the hardware CAD (meshopt) needs');
  }
  await decoder.ready;
  const loader = new GLTFLoader().setMeshoptDecoder(decoder);
  const gltf = await new Promise<{ scene: Object3D }>((resolve, reject) => {
    loader.parse(buffer, '', resolve, reject);
  });
  return gltf.scene;
}
