/**
 * Everything the shadow maps depend on, as a flat list of numbers: for each
 * visible shadow-casting light, its world matrix (and its target's); for each
 * visible shadow-casting mesh, its world matrix, geometry identity and
 * attribute versions, instance-matrix version (instanced meshes) and bone
 * matrices (skinned meshes). Two equal fingerprints mean the shadow maps
 * would render identically, so the previous ones are still exact.
 *
 * Allocation-free: writes into a reusable Fingerprint and compares in place.
 */
import type {
  BufferGeometry,
  DirectionalLight,
  InstancedMesh,
  Light,
  Mesh,
  Object3D,
  SkinnedMesh,
  SpotLight,
} from 'three';

export class Fingerprint {
  private data = new Float64Array(4096);
  private length = 0;
  private previousLength = -1;
  private changed = false;

  begin(): void {
    this.length = 0;
    this.changed = false;
  }

  push(v: number): void {
    if (this.length >= this.data.length) {
      const grown = new Float64Array(this.data.length * 2);
      grown.set(this.data);
      this.data = grown;
    }
    if (!this.changed && this.data[this.length] !== v) this.changed = true;
    this.data[this.length] = v;
    this.length += 1;
  }

  pushMatrix(elements: ArrayLike<number>): void {
    for (let i = 0; i < 16; i += 1) this.push(elements[i] ?? 0);
  }

  /** True when this fingerprint differs from the previous one (always true the first time). */
  end(): boolean {
    const differs = this.changed || this.length !== this.previousLength;
    this.previousLength = this.length;
    return differs;
  }
}

function pushGeometry(fp: Fingerprint, g: BufferGeometry): void {
  fp.push(g.id);
  const pos = g.getAttribute('position') as { version?: number } | undefined;
  fp.push(pos?.version ?? -1);
  fp.push(g.index?.version ?? -1);
}

/** Write the scene's shadow fingerprint into `fp`; true when it changed. Matrices must be current. */
export function shadowInputsChanged(scene: Object3D, fp: Fingerprint): boolean {
  fp.begin();
  scene.traverseVisible((o) => {
    if ((o as Light).isLight) {
      if (!o.castShadow) return;
      fp.pushMatrix(o.matrixWorld.elements);
      const target = (o as DirectionalLight | SpotLight).target as Object3D | undefined;
      if (target) fp.pushMatrix(target.matrixWorld.elements);
      return;
    }
    if (!(o as Mesh).isMesh || !o.castShadow) return;
    fp.push(o.id);
    fp.pushMatrix(o.matrixWorld.elements);
    pushGeometry(fp, (o as Mesh).geometry);
    if ((o as InstancedMesh).isInstancedMesh) {
      const im = o as InstancedMesh;
      fp.push(im.count);
      fp.push(im.instanceMatrix.version);
    }
    if ((o as SkinnedMesh).isSkinnedMesh) {
      for (const bone of (o as SkinnedMesh).skeleton.bones)
        fp.pushMatrix(bone.matrixWorld.elements);
    }
  });
  return fp.end();
}
