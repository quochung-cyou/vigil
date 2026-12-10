/**
 * One GPU texture per image, across the humans' files: a character's LOD0
 * and LOD1 files carry the same images byte for byte (the pack keeps the
 * textures and decimates only the meshes), and some images are shared
 * between characters. Each file decodes its own copy, so without this every
 * copy was uploaded and kept on the GPU (2026-11-13: 64.6 of the humans'
 * 100.6 Mpx of images are byte-identical duplicates; the care home uploaded
 * 89 Mpx on entry).
 *
 * After a file loads, each of its images is keyed by the SHA-256 of its
 * bytes; a texture whose image was seen before takes that image's Source,
 * which three.js uploads once for every texture with the same sampling
 * (WebGLTextures caches by source and parameters). The pixels are the same
 * bytes, so nothing on screen changes; only duplicates are dropped.
 */
import type { Material, Object3D, Source, Texture } from 'three';

/** The parts of a loaded glTF this reads (three-stdlib's GLTFLoader result). */
export interface LoadedGltf {
  scene: Object3D;
  parser: {
    json: {
      textures?: { source?: number; extensions?: Record<string, { source?: number }> }[];
      images?: { bufferView?: number }[];
    };
    associations: Map<unknown, { textures?: number } | undefined>;
    getDependency(type: 'bufferView', index: number): Promise<ArrayBuffer>;
  };
}

/** The image index a texture's glTF texture reads (core `source`, or a format extension's). */
export function imageIndexOf(def: NonNullable<LoadedGltf['parser']['json']['textures']>[number]) {
  if (def.source !== undefined) return def.source;
  for (const ext of Object.values(def.extensions ?? {}))
    if (ext.source !== undefined) return ext.source;
  return null;
}

function texturesOf(material: Material): Texture[] {
  return Object.values(material).filter(
    (v): v is Texture => typeof v === 'object' && v !== null && (v as Texture).isTexture === true,
  );
}

async function sha256(bytes: ArrayBuffer): Promise<string> {
  const digest = new Uint8Array(await crypto.subtle.digest('SHA-256', bytes));
  return Array.from(digest, (b) => b.toString(16).padStart(2, '0')).join('');
}

/** Sources by image content, for the session. */
const canonical = new Map<string, Source>();

interface GltfLoader<T, E> {
  load(
    url: string,
    onLoad: (gltf: T) => void,
    onProgress?: (event: ProgressEvent) => void,
    onError?: (error: E) => void,
  ): unknown;
}

const wrapped = new WeakSet<object>();

/**
 * Share textures across every file `loader` loads whose URL `ours` accepts:
 * each such file's onLoad waits for shareTextures (a failure leaves the file
 * as loaded). Safe to call on every load (the loader is wrapped once).
 */
export function shareTexturesOnLoad<T, E>(
  loader: GltfLoader<T, E>,
  ours: (url: string) => boolean,
): void {
  if (wrapped.has(loader)) return;
  wrapped.add(loader);
  const load = loader.load.bind(loader);
  loader.load = (url, onLoad, onProgress, onError) =>
    load(
      url,
      ours(url)
        ? (gltf) => {
            const done = () => onLoad(gltf);
            shareTextures(gltf as unknown as LoadedGltf).then(done, done);
          }
        : onLoad,
      onProgress,
      onError,
    );
}

/** Give `gltf`'s textures the Source of any byte-identical image already loaded. */
export async function shareTextures(gltf: LoadedGltf): Promise<void> {
  const { json, associations } = gltf.parser;
  const keyOfImage = new Map<number, Promise<string | null>>();
  const imageKey = (image: number): Promise<string | null> => {
    let k = keyOfImage.get(image);
    if (!k) {
      const view = json.images?.[image]?.bufferView;
      k =
        view === undefined
          ? Promise.resolve(null)
          : gltf.parser.getDependency('bufferView', view).then(sha256);
      keyOfImage.set(image, k);
    }
    return k;
  };
  const textures = new Set<Texture>();
  gltf.scene.traverse((o) => {
    const m = (o as { material?: Material | Material[] }).material;
    for (const mat of Array.isArray(m) ? m : m ? [m] : [])
      for (const t of texturesOf(mat)) textures.add(t);
  });
  await Promise.all(
    [...textures].map(async (texture) => {
      const index = associations.get(texture)?.textures;
      const def = index === undefined ? undefined : json.textures?.[index];
      const image = def ? imageIndexOf(def) : null;
      const key = image === null ? null : await imageKey(image);
      if (!key) return;
      const seen = canonical.get(key);
      if (!seen) canonical.set(key, texture.source);
      else if (seen !== texture.source) texture.source = seen;
    }),
  );
}
