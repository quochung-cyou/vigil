/**
 * Body points from interleaved, quantized vertex data, as gltfpack stores the
 * site's humans: a uint16 VEC3 position padded to 8 bytes a vertex and an int8
 * normalized VEC3 normal padded to 4, which three's GLTFLoader loads as
 * InterleavedBufferAttributes. Sampled from `attribute.array` (the storage, 4
 * values a vertex) instead of the values, every point took coordinates from the
 * wrong vertices and the padding: on the packed humans the cloud fell up to
 * 200 mm off the figure, a shapeless blob in Points mode (2026-11-12 to -14).
 */
import {
  Bone,
  BufferAttribute,
  BufferGeometry,
  Group,
  InterleavedBuffer,
  InterleavedBufferAttribute,
  MeshBasicMaterial,
  Skeleton,
  SkinnedMesh,
  Vector3,
} from 'three';
import { describe, expect, it } from 'vitest';
import { attachFigurePoints, attributeValues, SIZE_PER_SPACING } from './bodyPointsBuild';

/** Never a coordinate or a normal: a read of it is a read of the padding. */
const PAD = 7777;
const PAD_NORMAL = 99;
/** gltfpack's dequantization: 1000 units are 0.1 m. */
const UNIT_M = 1e-4;

function paddedPositions(): InterleavedBufferAttribute {
  const corners = [
    [0, 0, 0],
    [1000, 0, 0],
    [0, 1000, 0],
    [1000, 1000, 0],
  ];
  const data = new Uint16Array(corners.flatMap((c) => [...c, PAD]));
  return new InterleavedBufferAttribute(new InterleavedBuffer(data, 4), 3, 0, false);
}

function paddedNormals(): InterleavedBufferAttribute {
  const data = new Int8Array(
    [0, 0, 127, PAD_NORMAL].concat(
      [0, 0, 127, PAD_NORMAL],
      [0, 0, 127, PAD_NORMAL],
      [0, 0, 127, PAD_NORMAL],
    ),
  );
  return new InterleavedBufferAttribute(new InterleavedBuffer(data, 4), 3, 0, true);
}

/** A 0.1 m square at z = 0 in the figure's frame, skinned to one bone, stored as gltfpack stores it. */
function packedSquare(): { root: Group; mesh: SkinnedMesh } {
  const g = new BufferGeometry();
  g.setAttribute('position', paddedPositions());
  g.setAttribute('normal', paddedNormals());
  g.setAttribute('skinIndex', new BufferAttribute(new Uint8Array(16), 4));
  const weights = new Uint8Array([255, 0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0]);
  g.setAttribute('skinWeight', new BufferAttribute(weights, 4, true));
  g.setIndex([0, 1, 2, 1, 3, 2]);
  const root = new Group();
  const bone = new Bone();
  bone.name = 'root';
  root.add(bone);
  const mesh = new SkinnedMesh(g, new MeshBasicMaterial());
  mesh.name = 'body';
  mesh.scale.setScalar(UNIT_M);
  root.add(mesh);
  root.updateMatrixWorld(true);
  mesh.bind(new Skeleton([bone]), mesh.matrixWorld);
  return { root, mesh };
}

describe('body points from interleaved, quantized vertex data', () => {
  it('reads the values through the accessor, not the storage', () => {
    const p = attributeValues(paddedPositions());
    expect(Array.from(p)).toEqual([0, 0, 0, 1000, 0, 0, 0, 1000, 0, 1000, 1000, 0]);
    const n = attributeValues(paddedNormals());
    expect(n).toHaveLength(12);
    for (let i = 0; i < 4; i += 1)
      expect([n[i * 3], n[i * 3 + 1], n[i * 3 + 2]]).toEqual([0, 0, 1]);
  });

  it('puts every sample on the square, with its normal', () => {
    const { root, mesh } = packedSquare();
    const material = new MeshBasicMaterial();
    const pts = attachFigurePoints(root, root, material, material);
    expect(pts).not.toBeNull();
    const body = pts?.body[0];
    expect(body).toBeDefined();
    const pos = body?.geometry.getAttribute('position') as BufferAttribute;
    const nor = body?.geometry.getAttribute('normal') as BufferAttribute;
    expect(pos.count).toBeGreaterThan(100);
    const v = new Vector3();
    let off = 0;
    for (let i = 0; i < pos.count; i += 1) {
      // Bind space is the mesh's quantized units; its bind matrix takes them to metres.
      v.fromBufferAttribute(pos, i).applyMatrix4(mesh.bindMatrix);
      const inside =
        Math.abs(v.z) < 1e-9 &&
        v.x >= -1e-9 &&
        v.x <= 0.1 + 1e-9 &&
        v.y >= -1e-9 &&
        v.y <= 0.1 + 1e-9;
      if (!inside) off += 1;
      expect(nor.getZ(i)).toBeCloseTo(1, 6);
    }
    expect(off).toBe(0);
    // Dot size in metres from the square's 0.01 m², not from its 10^6 quantized units².
    const level = pts?.levels[0];
    expect(level?.sizeM).toBeCloseTo(SIZE_PER_SPACING * Math.sqrt(0.01 / (level?.count ?? 1)), 9);
    pts?.release();
  });
});
