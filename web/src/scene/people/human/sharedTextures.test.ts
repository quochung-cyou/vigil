import { Group, Mesh, MeshStandardMaterial, Texture } from 'three';
import { describe, expect, it } from 'vitest';
import { imageIndexOf, shareTextures, type LoadedGltf } from './sharedTextures';

/**
 * A loaded file as the loader leaves it: one mesh whose material reads the
 * given images (bytes) through one texture each, every texture with its own
 * decoded Source, as each file decodes its own copy.
 */
function file(images: Uint8Array[], useWebp = false) {
  const textures = images.map(() => new Texture());
  const material = new MeshStandardMaterial({ map: textures[0] ?? null });
  if (textures[1]) material.normalMap = textures[1];
  const scene = new Group();
  scene.add(new Mesh(undefined, material));
  const associations = new Map<unknown, { textures?: number }>(
    textures.map((t, i) => [t, { textures: i }]),
  );
  const gltf: LoadedGltf = {
    scene,
    parser: {
      json: {
        textures: images.map((_, i) =>
          useWebp ? { extensions: { EXT_texture_webp: { source: i } } } : { source: i },
        ),
        images: images.map((_, i) => ({ bufferView: i })),
      },
      associations,
      getDependency: (_type, index) =>
        Promise.resolve((images[index] as Uint8Array).slice().buffer),
    },
  };
  return { gltf, textures };
}

const bytes = (...v: number[]) => new Uint8Array(v);

describe('shareTextures', () => {
  it('gives a second file the Source of a byte-identical image, and never of a different one', async () => {
    const lod0 = file([bytes(1, 2, 3, 4), bytes(9, 9, 9)]);
    const lod1 = file([bytes(1, 2, 3, 4), bytes(9, 9, 8)], true);
    const before = lod1.textures.map((t) => t.source);
    await shareTextures(lod0.gltf);
    await shareTextures(lod1.gltf);
    // The same base colour bytes: one Source for both files (one upload).
    expect(lod1.textures[0]?.source).toBe(lod0.textures[0]?.source);
    // Different normal-map bytes: each keeps its own.
    expect(lod1.textures[1]?.source).toBe(before[1]);
    expect(lod1.textures[1]?.source).not.toBe(lod0.textures[1]?.source);
  });

  it('shares across characters too, and leaves textures without a glTF image alone', async () => {
    const a = file([bytes(5, 6, 7)]);
    const b = file([bytes(5, 6, 7)]);
    await shareTextures(a.gltf);
    await shareTextures(b.gltf);
    expect(b.textures[0]?.source).toBe(a.textures[0]?.source);
    const loose = file([bytes(42)]);
    loose.gltf.parser.associations.clear();
    const own = loose.textures[0]?.source;
    await shareTextures(loose.gltf);
    expect(loose.textures[0]?.source).toBe(own);
  });
});

describe('imageIndexOf', () => {
  it('reads the core source or a format extension’s', () => {
    expect(imageIndexOf({ source: 3 })).toBe(3);
    expect(imageIndexOf({ extensions: { EXT_texture_webp: { source: 2 } } })).toBe(2);
    expect(imageIndexOf({})).toBeNull();
  });
});
