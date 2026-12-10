/**
 * The duvet as a three.js mesh: the drape of ./duvet.ts (vigil-body
 * `duvet`'s copy) over the scene's grid, breathed each frame by its linear
 * fields, and the drape body read from a posed rig.
 */
import { BufferAttribute, BufferGeometry, Mesh, MeshStandardMaterial, Vector3, type Object3D, type SkinnedMesh } from 'three';
import { bedWorld, GRID_M, WIDTH_M, type DrapeBody, type DuvetDrape } from './duvet';

/** A light cotton cover: its look on the page only (vigil-optics does not model a duvet yet, so the simulated camera does not see it). */
export const DUVET_MATERIAL = new MeshStandardMaterial({ color: '#ebe7df', roughness: 0.92 });

/** The drape as a mesh in the scene frame (x, height, −y), the grid's triangles facing up. */
export function duvetMesh(d: DuvetDrape): Mesh {
  const { nu, nv, u0 } = d.grid;
  const pos = new Float32Array(nu * nv * 3);
  for (let i = 0; i < nu; i++) {
    for (let j = 0; j < nv; j++) {
      const k = i * nv + j;
      const [x, y] = bedWorld(d.bed, u0 + i * GRID_M, -WIDTH_M / 2 + j * GRID_M);
      pos[3 * k] = x;
      pos[3 * k + 1] = d.heights[k] ?? 0;
      pos[3 * k + 2] = -y;
    }
  }
  const index: number[] = [];
  for (let i = 0; i < nu - 1; i++) {
    for (let j = 0; j < nv - 1; j++) {
      const a = i * nv + j;
      const b = (i + 1) * nv + j;
      const c = i * nv + j + 1;
      const e = (i + 1) * nv + j + 1;
      index.push(a, b, e, a, e, c);
    }
  }
  const geometry = new BufferGeometry();
  geometry.setAttribute('position', new BufferAttribute(pos, 3));
  geometry.setIndex(index);
  geometry.computeVertexNormals();
  const mesh = new Mesh(geometry, DUVET_MATERIAL);
  mesh.receiveShadow = true;
  return mesh;
}

/** Write the surface at excursions `chestM`, `abdomenM`: base + c·fieldChest + a·fieldAbdomen. */
export function breatheDuvet(mesh: Mesh, d: DuvetDrape, chestM: number, abdomenM: number): void {
  const attr = mesh.geometry.getAttribute('position');
  if (!(attr instanceof BufferAttribute)) return;
  const arr = attr.array;
  for (let k = 0; k < d.heights.length; k++) {
    arr[3 * k + 1] = (d.heights[k] ?? 0) + chestM * (d.fieldChest[k] ?? 0) + abdomenM * (d.fieldAbdomen[k] ?? 0);
  }
  attr.needsUpdate = true;
}

/** The drape body of a posed rig: the shown opaque skinned surfaces and the shoulder and hip joints (simulator frame). */
export function rigBody(root: Object3D): DrapeBody {
  const skin: number[] = [];
  const v = new Vector3();
  const joints = new Map<string, [number, number]>();
  root.updateMatrixWorld(true);
  root.traverseVisible((o) => {
    const mesh = o as SkinnedMesh;
    if (mesh.isSkinnedMesh) {
      const material = Array.isArray(mesh.material) ? mesh.material[0] : mesh.material;
      // vigil-body drapes over the opaque parts (glTF alphaMode MASK → alphaTest).
      if ((material?.alphaTest ?? 0) > 0) return;
      const n = mesh.geometry.getAttribute('position').count;
      for (let i = 0; i < n; i++) {
        mesh.getVertexPosition(i, v);
        v.applyMatrix4(mesh.matrixWorld);
        skin.push(v.x, -v.z, v.y);
      }
    }
  });
  root.traverse((o) => {
    if ((o as { isBone?: boolean }).isBone && ['upperarm_l', 'upperarm_r', 'thigh_l', 'thigh_r'].includes(o.name) && !joints.has(o.name)) {
      o.getWorldPosition(v);
      joints.set(o.name, [v.x, -v.z]);
    }
  });
  const at = (name: string): [number, number] => joints.get(name) ?? [Number.NaN, Number.NaN];
  return { skin, shoulders: [at('upperarm_l'), at('upperarm_r')], hips: [at('thigh_l'), at('thigh_r')] };
}
