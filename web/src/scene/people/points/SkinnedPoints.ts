/**
 * A skinned mesh the renderer draws as GL_POINTS.
 *
 * three.js has no skinned points object, but its renderer decides the draw
 * mode from `isMesh` / `isPoints` and skinning from `isSkinnedMesh` alone
 * (r173: WebGLRenderer.projectObject and renderBufferDirect, WebGLObjects
 * updating the skeleton, setProgram binding the bone texture, the program's
 * USE_SKINNING define). A SkinnedMesh flagged as points therefore gets the
 * whole skinning path — the same bone texture as the person's mesh, updated
 * once per frame — and is drawn as points. No CPU skinning, nothing per frame.
 *
 * Bound in attached mode with the source mesh's bind matrix, its vertices
 * land where the mesh's would (world = Σ wᵢ · boneᵢ · bindMatrix · p),
 * wherever the object itself sits in the scene graph.
 */
import { SkinnedMesh, type BufferGeometry, type Material } from 'three';

export class SkinnedPoints extends SkinnedMesh {
  constructor(geometry: BufferGeometry, material: Material) {
    super(geometry, material);
    const flags = this as unknown as { isMesh: boolean; isPoints: boolean };
    flags.isMesh = false;
    flags.isPoints = true;
    this.frustumCulled = false;
    this.castShadow = false;
    this.receiveShadow = false;
    this.userData.vigilPoints = true;
  }

  /** Not pickable: the figure's own mesh (or nothing) answers pointer queries. */
  override raycast(): void {}
}

/** Objects this module created (never treated as a person's own meshes). */
export function isVigilPoints(o: { userData: Record<string, unknown> }): boolean {
  return o.userData.vigilPoints === true;
}
