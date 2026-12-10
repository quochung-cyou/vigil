/**
 * Builds a person's point-cloud body and skeleton overlay from the skinned
 * meshes of their rigged figure (scene/people/human), bound to the very
 * same bones, so the points follow whatever pose drives the mesh.
 *
 * - Levels of detail: a figure may carry several mesh sets (the wing's far
 *   views); same-named meshes ranked by vertex count give each mesh its
 *   level. Points are sampled from the finest level; coarser levels draw a
 *   prefix of the same points (the samples are independent, so a prefix is
 *   uniform), sized up to cover the same surface.
 * - Budget: about two points per three source triangles of a level [D],
 *   1,500 to 16,000 points per figure [D]; at 16,000 points the dots are
 *   about 1 cm apart on an adult, so the body reads as a surface up close.
 * - Sharing: every person of a character shares the sampled buffers (one
 *   upload per character); each person's draw count is set just before its
 *   own draw (onBeforeRender), so people at different levels share them too.
 *   Buffers are released when the last person using them goes.
 * - Eyes, brows and lashes are not sampled [D]: sub-centimetre detail that
 *   dots cannot show. Alpha-tested surfaces (hair cards) keep only samples
 *   on texels their own alpha test keeps.
 */
import {
  BufferAttribute,
  BufferGeometry,
  Matrix4,
  Sphere,
  Texture,
  Vector3,
  type Bone,
  type InterleavedBufferAttribute,
  type Material,
  type Object3D,
  type SkinnedMesh,
} from 'three';
import { isVigilPoints, SkinnedPoints } from './SkinnedPoints';
import { skeletonSamples, type BindJoint } from './skeletonSamples';
import { sampleSurfaces, type SourceSurface } from './surfaceSamples';

export const POINTS_PER_TRIANGLE = 0.66;
export const MAX_POINTS = 16000;
export const MIN_POINTS = 1500;
/** Dot diameter as a multiple of the mean spacing [D]: dots just touch, gaps stay visible. */
export const SIZE_PER_SPACING = 1.25;
/** Meshes left out of the cloud, by name (MPFB eyes are "low-poly") [D]. */
const SKIPPED_MESH = /^(eyebrow|eyelash|low-poly)/i;
/** Seed of the surface samples (fixed: the same person looks the same on every page). */
const SAMPLE_SEED = 0x7e70;
/** Bone matrices are equal within this (rest poses agree to float precision). */
const INVERSE_EPS = 1e-4;

/** Everything a figure's points need per level of detail. */
export interface PointLevel {
  /** Points drawn at this level (a prefix of the samples). */
  count: number;
  /** Mean dot diameter at this level, m. */
  sizeM: number;
}

/** One person's skinned meshes, by level of detail (0 finest). */
export interface FigureMeshes {
  all: readonly SkinnedMesh[];
  levelOf: ReadonlyMap<SkinnedMesh, number>;
  /** The largest mesh of each level (the body): visible when its level is shown. */
  representative: readonly SkinnedMesh[];
  /** The finest level's sampled meshes, in a stable order. */
  sources: readonly SkinnedMesh[];
}

/** The skinned meshes under `root` that belong to the figure (not ones this module added). */
export function figureMeshes(root: Object3D): FigureMeshes {
  const all: SkinnedMesh[] = [];
  const stack: Object3D[] = [root];
  while (stack.length) {
    const o = stack.pop();
    if (!o || isVigilPoints(o)) continue;
    if ((o as SkinnedMesh).isSkinnedMesh) all.push(o as SkinnedMesh);
    for (let i = o.children.length - 1; i >= 0; i -= 1) {
      const c = o.children[i];
      if (c) stack.push(c);
    }
  }
  const vertices = (m: SkinnedMesh) => m.geometry.getAttribute('position').count;
  const byName = new Map<string, SkinnedMesh[]>();
  for (const m of all) {
    const list = byName.get(m.name) ?? [];
    list.push(m);
    byName.set(m.name, list);
  }
  const levelOf = new Map<SkinnedMesh, number>();
  for (const list of byName.values()) {
    list.sort((a, b) => vertices(b) - vertices(a));
    list.forEach((m, i) => levelOf.set(m, i));
  }
  const levels = Math.max(0, ...levelOf.values()) + 1;
  const representative: SkinnedMesh[] = [];
  for (let l = 0; l < levels; l += 1) {
    let best: SkinnedMesh | null = null;
    for (const m of all)
      if (levelOf.get(m) === l && (!best || vertices(m) > vertices(best))) best = m;
    if (best) representative.push(best);
  }
  const sources = all.filter((m) => levelOf.get(m) === 0 && !SKIPPED_MESH.test(m.name));
  return { all, levelOf, representative, sources };
}

function triangles(m: SkinnedMesh): number {
  const g = m.geometry;
  return Math.floor((g.index ? g.index.count : g.getAttribute('position').count) / 3);
}

/** Points drawn for a level with this many source triangles. */
export function pointsForTriangles(tris: number, cap = MAX_POINTS): number {
  return Math.max(MIN_POINTS, Math.min(cap, Math.round(tris * POINTS_PER_TRIANGLE)));
}

function fract(x: number): number {
  return x - Math.floor(x);
}

const alphaMaps = new WeakMap<Texture, (u: number, v: number) => number>();

/** The alpha channel of a texture's image, read once (load time) through a 2D canvas. */
function alphaLookup(texture: Texture): (u: number, v: number) => number {
  const cached = alphaMaps.get(texture);
  if (cached) return cached;
  const img = texture.image as (CanvasImageSource & { width: number; height: number }) | null;
  if (!img?.width || !img.height)
    throw new Error(`body points: texture ${texture.name} has no image`);
  const scale = Math.min(1, 512 / Math.max(img.width, img.height));
  const w = Math.max(1, Math.round(img.width * scale));
  const h = Math.max(1, Math.round(img.height * scale));
  const canvas = document.createElement('canvas');
  canvas.width = w;
  canvas.height = h;
  const ctx = canvas.getContext('2d', { willReadFrequently: true });
  if (!ctx) throw new Error('body points: no 2D canvas to read hair alpha');
  ctx.drawImage(img, 0, 0, w, h);
  const data = ctx.getImageData(0, 0, w, h).data;
  const flip = texture.flipY;
  const lookup = (u: number, v: number): number => {
    const x = Math.min(w - 1, Math.floor(fract(u) * w));
    const fv = fract(v);
    const y = Math.min(h - 1, Math.floor((flip ? 1 - fv : fv) * h));
    return data[(y * w + x) * 4 + 3] ?? 0;
  };
  alphaMaps.set(texture, lookup);
  return lookup;
}

function textureProp(m: Material, key: 'map' | 'alphaMap'): Texture | null {
  const value: unknown = key in m ? (m as unknown as Record<string, unknown>)[key] : null;
  return value instanceof Texture ? value : null;
}

/** The texel test of an alpha-tested material, or null for an opaque one. */
function keepTest(material: Material | Material[]): ((u: number, v: number) => boolean) | null {
  const m = Array.isArray(material) ? material[0] : material;
  if (!m || !(m.alphaTest > 0)) return null;
  // glTF materials (MeshStandardMaterial): alpha from the alpha map, else the base colour map.
  const tex = textureProp(m, 'alphaMap') ?? textureProp(m, 'map');
  if (!tex) return null;
  const alpha = alphaLookup(tex);
  const threshold = m.alphaTest * 255;
  return (u, v) => alpha(u, v) >= threshold;
}

function inversesMatch(a: Matrix4, b: Matrix4): boolean {
  for (let k = 0; k < 16; k += 1)
    if (Math.abs((a.elements[k] ?? 0) - (b.elements[k] ?? 0)) > INVERSE_EPS) return false;
  return true;
}

/** Source bone index → bind bone index, or null when the rest poses disagree. */
function boneRemap(src: SkinnedMesh, bind: SkinnedMesh): Uint16Array | null {
  const remap = new Uint16Array(src.skeleton.bones.length);
  for (let i = 0; i < src.skeleton.bones.length; i += 1) {
    const j = bind.skeleton.bones.indexOf(src.skeleton.bones[i] as Bone);
    const a = src.skeleton.boneInverses[i];
    const b = bind.skeleton.boneInverses[j];
    if (j < 0 || !a || !b || !inversesMatch(a, b)) return null;
    remap[i] = j;
  }
  return remap;
}

/**
 * The inverse of a mesh's bind matrix. Not `bindMatrixInverse`: in attached
 * mode three.js keeps that equal to the inverse of the mesh's *current*
 * world matrix, which would bake wherever the figure stands at build time
 * into the shared samples.
 */
function inverseBind(m: SkinnedMesh): Matrix4 {
  return new Matrix4().copy(m.bindMatrix).invert();
}

/**
 * Metres per unit of a mesh's bind space (where bindJoints puts the joints).
 * The packed humans store quantized positions (gltfpack, about 0.1 mm a
 * unit); the inverse bind matrices carry that scale into the bones' own
 * metric space, after the bind matrix.
 */
function bindUnitM(m: SkinnedMesh): number {
  const inverse = m.skeleton.boneInverses[0];
  return inverse ? m.bindMatrix.getMaxScaleOnAxis() * inverse.getMaxScaleOnAxis() : 1;
}

/**
 * An attribute's values, `itemSize` a vertex and nothing between, read through its accessor.
 * Not `attribute.array`: that is the storage, and gltfpack's storage is not the values. The packed
 * humans pad a uint16 VEC3 position to 8 bytes a vertex and an int8 VEC3 normal to 4, which
 * three's GLTFLoader loads as InterleavedBufferAttributes whose `.array` is the whole interleaved
 * buffer; normalized attributes (the normals, the weights) store integers for fractions.
 * getComponent honours the stride, the offset and `normalized`.
 */
export function attributeValues(attr: BufferAttribute | InterleavedBufferAttribute): Float32Array {
  const n = attr.count;
  const k = attr.itemSize;
  const out = new Float32Array(n * k);
  for (let i = 0; i < n; i += 1)
    for (let c = 0; c < k; c += 1) out[i * k + c] = attr.getComponent(i, c);
  return out;
}

type Attribute = BufferAttribute | InterleavedBufferAttribute;

function surfaceOf(src: SkinnedMesh, bind: SkinnedMesh, remap: Uint16Array): SourceSurface {
  const g = src.geometry;
  const toTarget = inverseBind(bind).multiply(src.bindMatrix);
  const uv = g.getAttribute('uv') as Attribute | undefined;
  return {
    positions: attributeValues(g.getAttribute('position')),
    normals: attributeValues(g.getAttribute('normal')),
    uvs: uv ? attributeValues(uv) : null,
    skinIndex: attributeValues(g.getAttribute('skinIndex')),
    skinWeight: attributeValues(g.getAttribute('skinWeight')),
    // An index accessor has no stride in glTF (and is never normalized): its array is its values.
    index: g.index ? g.index.array : null,
    toTarget: toTarget.elements,
    boneRemap: remap,
    keep: keepTest(src.material),
  };
}

/** A set of sources skinned with one bind mesh's skeleton (usually the whole figure). */
interface Group {
  /** Index into FigureMeshes.sources of the mesh the points bind with. */
  bindIndex: number;
  geometry: BufferGeometry;
  /** Points at the finest level. */
  count: number;
}

/** What every person of a character shares. */
interface Shared {
  groups: Group[];
  /** Points at the finest level, all groups together. */
  total: number;
  /** Area the points cover (alpha-rejected texels excluded), m². */
  visibleArea: number;
  skeleton: BufferGeometry;
  /** Index into FigureMeshes.sources of the mesh the skeleton binds with. */
  skeletonBindIndex: number;
  users: number;
}

const shared = new WeakMap<BufferGeometry, Shared>();

function pointsGeometry(s: ReturnType<typeof sampleSurfaces>): BufferGeometry {
  const g = new BufferGeometry();
  g.setAttribute('position', new BufferAttribute(s.position, 3));
  g.setAttribute('normal', new BufferAttribute(s.normal, 3));
  g.setAttribute('skinIndex', new BufferAttribute(s.skinIndex, 4));
  g.setAttribute('skinWeight', new BufferAttribute(s.skinWeight, 4));
  g.setAttribute('aSeed', new BufferAttribute(s.seed, 1));
  g.boundingSphere = new Sphere(new Vector3(0, 1, 0), 1.5);
  return g;
}

/** Bind-space joint positions of the bind mesh's skeleton, plus the crown. */
function bindJoints(bind: SkinnedMesh): Map<string, BindJoint> {
  const bones = bind.skeleton.bones;
  const joints = new Map<string, BindJoint>();
  const rest = new Matrix4();
  const p = new Vector3();
  const toBind = inverseBind(bind);
  bones.forEach((bone, i) => {
    const inverse = bind.skeleton.boneInverses[i];
    if (!inverse) return;
    // Rest-pose world origin of the bone, then into the bind mesh's bind space.
    rest.copy(inverse).invert();
    p.setFromMatrixPosition(rest).applyMatrix4(toBind);
    const parent = (bone.parent as Bone | null)?.isBone ? bones.indexOf(bone.parent as Bone) : -1;
    joints.set(bone.name, { position: [p.x, p.y, p.z], bone: i, parentBone: parent });
  });
  const head = joints.get('head');
  if (head) {
    // The crown: the head's origin raised to the top of the body mesh in the rest pose.
    const pos = bind.geometry.getAttribute('position') as BufferAttribute;
    const v = new Vector3();
    let top = -Infinity;
    for (let i = 0; i < pos.count; i += 1) {
      v.fromBufferAttribute(pos, i).applyMatrix4(bind.bindMatrix);
      if (v.y > top) top = v.y;
    }
    const headRest = new Vector3(...head.position).applyMatrix4(bind.bindMatrix);
    const crown = new Vector3(headRest.x, top, headRest.z).applyMatrix4(toBind);
    joints.set('crown', {
      position: [crown.x, crown.y, crown.z],
      bone: head.bone,
      parentBone: head.parentBone,
    });
  }
  return joints;
}

/**
 * Points and dot size per level of this figure: the finest draws every
 * sample; coarser levels the same rule on their own triangle count (never
 * more than the finest), with dots sized to cover the same surface.
 */
export function pointLevels(
  meshes: FigureMeshes,
  total: number,
  visibleArea: number,
): PointLevel[] {
  const levelTris: number[] = [];
  for (const m of meshes.all) {
    if (SKIPPED_MESH.test(m.name)) continue;
    const l = meshes.levelOf.get(m) ?? 0;
    levelTris[l] = (levelTris[l] ?? 0) + triangles(m);
  }
  return meshes.representative.map((_, l) => {
    const count = l === 0 ? total : pointsForTriangles(levelTris[l] ?? 0, total);
    return { count, sizeM: SIZE_PER_SPACING * Math.sqrt(visibleArea / count) };
  });
}

function buildShared(meshes: FigureMeshes): Shared {
  const { sources } = meshes;
  // Group sources by the first earlier source whose skeleton they can be skinned with.
  const groupOf: { bindIndex: number; surfaces: SourceSurface[]; tris: number }[] = [];
  sources.forEach((src, i) => {
    for (const grp of groupOf) {
      const bind = sources[grp.bindIndex];
      const remap = bind ? boneRemap(src, bind) : null;
      if (bind && remap) {
        grp.surfaces.push(surfaceOf(src, bind, remap));
        grp.tris += triangles(src);
        return;
      }
    }
    const own = boneRemap(src, src);
    if (!own) throw new Error(`body points: ${src.name} has an inconsistent skeleton`);
    groupOf.push({ bindIndex: i, surfaces: [surfaceOf(src, src, own)], tris: triangles(src) });
  });
  const totalTris = groupOf.reduce((s, g) => s + g.tris, 0);
  const total = pointsForTriangles(totalTris);
  let visibleArea = 0;
  const groups: Group[] = groupOf.map((grp) => {
    const count = Math.max(1, Math.round((total * grp.tris) / totalTris));
    const samples = sampleSurfaces(grp.surfaces, count, SAMPLE_SEED + grp.bindIndex);
    // The samples' area is in their bind space's units: about 0.1 mm a unit on the packed humans
    // (bindUnitM), so the dot size taken from it was 10^4 times too large and every dot drew at
    // the shader's 28 px cap, a blob.
    const bind = sources[grp.bindIndex];
    const unitM = bind ? bindUnitM(bind) : 1;
    visibleArea += samples.areaM2 * unitM * unitM * samples.keptFraction;
    return { bindIndex: grp.bindIndex, geometry: pointsGeometry(samples), count };
  });
  const skeletonBindIndex = groupOf[0]?.bindIndex ?? 0;
  const bind = sources[skeletonBindIndex];
  if (!bind) throw new Error('body points: no source mesh');
  const sk = skeletonSamples(bindJoints(bind), bindUnitM(bind));
  const skeleton = new BufferGeometry();
  skeleton.setAttribute('position', new BufferAttribute(sk.position, 3));
  skeleton.setAttribute('skinIndex', new BufferAttribute(sk.skinIndex, 4));
  skeleton.setAttribute('skinWeight', new BufferAttribute(sk.skinWeight, 4));
  skeleton.setAttribute('aSize', new BufferAttribute(sk.size, 1));
  skeleton.boundingSphere = new Sphere(new Vector3(0, 1, 0), 1.5);
  return { groups, total, visibleArea, skeleton, skeletonBindIndex, users: 0 };
}

/** A person's points: their own objects over the shared buffers. */
export interface FigurePoints {
  meshes: FigureMeshes;
  levels: readonly PointLevel[];
  body: readonly SkinnedPoints[];
  skeleton: SkinnedPoints;
  /** Points drawn now (set per frame from the shown level; read just before each draw). */
  drawFraction: { value: number };
  /** Detach from the figure and release the shared buffers if this was the last user. */
  release: () => void;
}

/**
 * Attach a point body and skeleton to the figure under `root`, skinned with
 * its bones, using the given materials. The objects are added to `parent`
 * (any node: in attached bind mode the bones alone place the points); a
 * parent under the figure's root inherits its visibility.
 */
export function attachFigurePoints(
  root: Object3D,
  parent: Object3D,
  bodyMaterial: Material,
  skeletonMaterial: Material,
): FigurePoints | null {
  const meshes = figureMeshes(root);
  const key = meshes.sources[0]?.geometry;
  if (!key) return null;
  let s = shared.get(key);
  if (!s) {
    s = buildShared(meshes);
    shared.set(key, s);
  }
  s.users += 1;
  const drawFraction = { value: 1 };
  const body = s.groups.map((grp) => {
    const bind = meshes.sources[grp.bindIndex];
    if (!bind) throw new Error('body points: bind mesh missing in this figure');
    const pts = new SkinnedPoints(grp.geometry, bodyMaterial);
    pts.bind(bind.skeleton, bind.bindMatrix);
    // Shared buffers, own draw count: set just before this object's draw.
    const geometry = grp.geometry;
    const count = grp.count;
    pts.onBeforeRender = () => {
      geometry.setDrawRange(0, Math.max(1, Math.round(count * drawFraction.value)));
    };
    parent.add(pts);
    return pts;
  });
  const skBind = meshes.sources[s.skeletonBindIndex];
  if (!skBind) throw new Error('body points: skeleton bind mesh missing in this figure');
  const skeleton = new SkinnedPoints(s.skeleton, skeletonMaterial);
  skeleton.bind(skBind.skeleton, skBind.bindMatrix);
  skeleton.renderOrder = 20;
  parent.add(skeleton);
  const entry = s;
  const release = () => {
    for (const p of body) p.removeFromParent();
    skeleton.removeFromParent();
    entry.users -= 1;
    if (entry.users === 0) {
      for (const grp of entry.groups) grp.geometry.dispose();
      entry.skeleton.dispose();
      shared.delete(key);
    }
  };
  const levels = pointLevels(meshes, s.total, s.visibleArea);
  return { meshes, levels, body, skeleton, drawFraction, release };
}
