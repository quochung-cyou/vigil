/**
 * Loading the rigged humans: one load per character and level of detail
 * (drei's useGLTF cache), cloned per person with SkeletonUtils so every
 * person has its own pose while sharing geometry, textures and materials. The
 * files are packed with meshopt (tools/assets/pack_glb.py), the same files
 * the IR renderer reads through vigil-glb; three-stdlib's MeshoptDecoder
 * carries its WebAssembly inline, so nothing is fetched from anywhere but
 * this site (no Draco: the files do not use it).
 *
 * A person can carry several levels of detail at once (far views switch
 * between them). They share ONE bone hierarchy and ONE AnimationMixer: the
 * first level's clone provides the bones and clips, and every other level's
 * skinned meshes are re-parented into it and bound to those same bones (all
 * files share one 53-bone rig, same names). Switching level then only
 * toggles which meshes are visible.
 */
import { useGLTF } from '@react-three/drei';
import {
  AnimationMixer,
  LoopOnce,
  LoopRepeat,
  Skeleton,
  type AnimationAction,
  type AnimationClip,
  type Bone,
  type Matrix4,
  type Object3D,
  type SkinnedMesh,
} from 'three';
import { clone as cloneSkinned } from 'three/examples/jsm/utils/SkeletonUtils.js';
import type { Role } from '@/data/contract';
import { assetUrl } from '@/data/config';
import { trackLoaderProgress } from '@/data/load/loaderProgress';
import { CHARACTER_IDS, HUMANS, LODS, type CharacterId, type Lod } from './humanManifest';
import { characterFor, WALK_CLIPS, type ClipName } from './humanRig';
import { shareTexturesOnLoad } from './sharedTextures';

export function humanUrl(character: CharacterId, lod: Lod): string {
  return assetUrl(`humans/${HUMANS[character].file[lod]}`);
}

/** The humans' files, by URL, for the stage loader: "The people", with the manifest's size. */
const HUMAN_FILES = new Map(
  CHARACTER_IDS.flatMap((id) =>
    LODS.map((lod) => [humanUrl(id, lod), HUMANS[id].bytes[lod]] as const),
  ),
);
const describeHuman = (url: string) => {
  const bytes = HUMAN_FILES.get(url);
  return bytes === undefined ? null : { label: 'The people', bytes };
};
/**
 * useGLTF's loader hook: the humans' downloads show in the stage loader (real
 * bytes), and their files share one GPU texture per image (the LODs repeat
 * the same images; sharedTextures).
 */
const withProgress: NonNullable<Parameters<typeof useGLTF>[3]> = (loader) => {
  shareTexturesOnLoad(loader, (url) => HUMAN_FILES.has(url));
  trackLoaderProgress(loader, describeHuman);
};

/** Start fetching every character at the given levels of detail (call at module load of a page). */
export function preloadHumans(...lods: Lod[]): void {
  for (const lod of lods)
    for (const id of CHARACTER_IDS) useGLTF.preload(humanUrl(id, lod), false, true, withProgress);
}

/** Start fetching only the characters these people are drawn as, at the given levels of detail. */
export function preloadHumansFor(
  people: readonly { id: string; role: Role }[],
  ...lods: Lod[]
): void {
  const ids = new Set(people.map((p) => characterFor(p.id, p.role)));
  for (const lod of lods)
    for (const id of ids) useGLTF.preload(humanUrl(id, lod), false, true, withProgress);
}

/** Load a character (suspends until loaded; cached for the session). */
export function useHumanGltf(character: CharacterId, lod: Lod) {
  return useGLTF(humanUrl(character, lod), false, true, withProgress);
}

/** A loaded level of detail: its scene and (for the first level) its clips. */
export interface LoadedLod {
  lod: Lod;
  scene: Object3D;
  clips: readonly AnimationClip[];
}

/** One person's instance of a character: its own bones and mixer, one mesh set per level. */
export interface HumanRig {
  root: Object3D;
  mixer: AnimationMixer;
  actions: ReadonlyMap<ClipName, AnimationAction>;
  /** The skinned meshes of each level of detail carried. */
  meshes: ReadonlyMap<Lod, readonly SkinnedMesh[]>;
}

const INVERSE_EPS = 1e-5;

function sameInverses(a: readonly Matrix4[], b: readonly Matrix4[]): boolean {
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i += 1) {
    const x = a[i]?.elements;
    const y = b[i]?.elements;
    if (!x || !y) return false;
    for (let k = 0; k < 16; k += 1)
      if (Math.abs((x[k] ?? 0) - (y[k] ?? 0)) > INVERSE_EPS) return false;
  }
  return true;
}

function skinnedMeshes(root: Object3D): SkinnedMesh[] {
  const out: SkinnedMesh[] = [];
  root.traverse((o) => {
    if ((o as SkinnedMesh).isSkinnedMesh) out.push(o as SkinnedMesh);
  });
  return out;
}

/**
 * Bind `mesh` (from another level's file) to the person's bones, by bone
 * name. When its inverse bind matrices equal the shared skeleton's (the same
 * rig and rest pose), it shares that very Skeleton; otherwise it gets a
 * Skeleton over the same bones with its own inverses.
 */
function bindToBones(
  mesh: SkinnedMesh,
  bonesByName: ReadonlyMap<string, Bone>,
  shared: Skeleton,
): void {
  const own = mesh.skeleton;
  const bones = own.bones.map((b) => {
    const bone = bonesByName.get(b.name);
    if (!bone) throw new Error(`human LOD: bone ${b.name} missing from the shared rig`);
    return bone;
  });
  const sameOrder = bones.every((b, i) => b === shared.bones[i]);
  const skeleton =
    sameOrder && sameInverses(own.boneInverses, shared.boneInverses)
      ? shared
      : new Skeleton(
          bones,
          own.boneInverses.map((m) => m.clone()),
        );
  mesh.bind(skeleton, mesh.bindMatrix);
}

/**
 * Clone a person's levels of detail onto one bone hierarchy and prepare every
 * clip's action up front, so changing state later only re-weights existing
 * actions. Meshes cast and receive shadows; skinned meshes are not
 * frustum-culled (their bounds are the bind pose, not the current clip).
 * `levels[0]` provides the bones and the clips.
 */
export function buildHumanRig(levels: readonly LoadedLod[]): HumanRig {
  const first = levels[0];
  if (!first) throw new Error('human rig: no level of detail');
  const root = cloneSkinned(first.scene);
  const bonesByName = new Map<string, Bone>();
  root.traverse((o) => {
    if ((o as Bone).isBone) {
      bonesByName.set(o.name, o as Bone);
    }
  });
  const meshes = new Map<Lod, SkinnedMesh[]>();
  const firstMeshes = skinnedMeshes(root);
  meshes.set(first.lod, firstMeshes);
  const shared = firstMeshes[0]?.skeleton;
  for (const level of levels.slice(1)) {
    const copy = cloneSkinned(level.scene);
    const own = skinnedMeshes(copy);
    for (const mesh of own) {
      // Same place in the hierarchy as in its own file (the armature node of the same name).
      const parentName = mesh.parent?.name ?? '';
      const parent = (parentName && root.getObjectByName(parentName)) || root;
      parent.add(mesh);
      if (shared) bindToBones(mesh, bonesByName, shared);
    }
    meshes.set(level.lod, own);
  }
  for (const list of meshes.values()) {
    for (const m of list) {
      m.castShadow = true;
      m.receiveShadow = true;
      m.frustumCulled = false;
    }
  }
  const mixer = new AnimationMixer(root);
  const actions = new Map<ClipName, AnimationAction>();
  for (const clip of first.clips) {
    const action = mixer.clipAction(clip);
    const walk = WALK_CLIPS.has(clip.name as ClipName);
    action.setLoop(walk ? LoopRepeat : LoopOnce, walk ? Infinity : 1);
    action.clampWhenFinished = !walk;
    actions.set(clip.name as ClipName, action);
  }
  return { root, mixer, actions, meshes };
}

/** Show exactly one level's meshes (hidden meshes neither draw nor cast shadows). */
export function showLod(rig: HumanRig, lod: Lod): void {
  for (const [l, list] of rig.meshes) {
    const on = l === lod;
    for (const m of list) m.visible = on;
  }
}

/** Show every level's meshes (the load-time draw that uploads them all). */
export function showAllLods(rig: HumanRig): void {
  for (const list of rig.meshes.values()) for (const m of list) m.visible = true;
}
