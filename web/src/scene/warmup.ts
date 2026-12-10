/**
 * The scene's GPU work before its first frame, a little per frame (stage
 * kit, SceneWarmup): every texture uploaded (WebGLRenderer.initTexture) and
 * every material's program built and checked, in frames of WARMUP_BUDGET_MS,
 * instead of all of it inside the first rendered frame, where it was one
 * long task (the care home: 3,300 texture calls and some 40 programs).
 *
 * Programs: one WebGLRenderer.compile of the scene creates the programs of
 * every material it holds (where the driver has KHR_parallel_shader_compile
 * they then compile and link off the main thread); each is then finished in
 * turn, once the driver says it is ready, by its first use (getUniforms,
 * which reads the link status). Pure apart from the renderer calls it is
 * given, so it is tested without WebGL.
 */
import type { Material, Object3D, Texture } from 'three';

/** Main-thread time a warm-up frame may use, ms [D]: half a 60 Hz frame. */
export const WARMUP_BUDGET_MS = 8;
/** Steps in a row that find nothing new before the warm-up ends [D]: late React commits land. */
export const WARMUP_QUIET_STEPS = 3;

/** What a texture-like value is, as far as the warm-up cares. */
interface TextureLike {
  isTexture?: boolean;
  isVideoTexture?: boolean;
  isRenderTargetTexture?: boolean;
  image?: unknown;
}

function isUploadable(v: unknown): v is Texture {
  if (!v || typeof v !== 'object') return false;
  const t = v as TextureLike;
  // Video and render-target textures are filled by the page, not uploaded once.
  return (
    t.isTexture === true &&
    !t.isVideoTexture &&
    !t.isRenderTargetTexture &&
    t.image !== null &&
    t.image !== undefined
  );
}

/** Every texture a material reads: its maps and, for shader materials, its uniforms. */
export function texturesOf(material: Material): Texture[] {
  const out: Texture[] = [];
  for (const v of Object.values(material)) if (isUploadable(v)) out.push(v);
  const uniforms = (material as { uniforms?: Record<string, { value?: unknown }> }).uniforms;
  for (const u of Object.values(uniforms ?? {})) if (isUploadable(u?.value)) out.push(u.value);
  return out;
}

/** Materials and textures in `scene` (hidden objects included) not seen before. */
export function newWork(
  scene: Object3D,
  seenMaterials: WeakSet<Material>,
  seenTextures: WeakSet<Texture>,
): { materials: Material[]; textures: Texture[] } {
  const materials = new Set<Material>();
  const textures = new Set<Texture>();
  const sceneLike = scene as Object3D & { background?: unknown; environment?: unknown };
  for (const v of [sceneLike.background, sceneLike.environment])
    if (isUploadable(v) && !seenTextures.has(v)) textures.add(v);
  scene.traverse((o) => {
    const m = (o as { material?: Material | Material[] }).material;
    for (const mat of Array.isArray(m) ? m : m ? [m] : []) {
      if (seenMaterials.has(mat)) continue;
      materials.add(mat);
      for (const t of texturesOf(mat)) if (!seenTextures.has(t)) textures.add(t);
    }
  });
  return { materials: [...materials], textures: [...textures] };
}

/** A program to finish: `id` is the program itself (shared programs are finished once). */
export interface WarmupProgram {
  id: object;
  ready(): boolean;
  finish(): void;
}

/** The renderer calls a warm-up makes (a WebGLRenderer's, or a test's). */
export interface WarmupOps {
  /** Create the programs of every material in the scene (WebGLRenderer.compile). */
  compileScene(): void;
  initTexture(texture: Texture): void;
  /** The material's programs; each finished by its first use once `ready()`. */
  programsOf(material: Material): WarmupProgram[];
}

export interface WarmupState {
  seenMaterials: WeakSet<Material>;
  seenTextures: WeakSet<Texture>;
  textures: Texture[];
  programs: WarmupProgram[];
  seenPrograms: WeakSet<object>;
  done: number;
  quiet: number;
}

export function createWarmup(): WarmupState {
  return {
    seenMaterials: new WeakSet(),
    seenTextures: new WeakSet(),
    textures: [],
    programs: [],
    seenPrograms: new WeakSet(),
    done: 0,
    quiet: 0,
  };
}

/**
 * One warm-up frame: find what is new, then upload textures and finish
 * programs until `budgetMs` has passed (at least one item a frame, so it
 * always moves). Returns the counts for the loader and whether it is over.
 */
export function warmupStep(
  s: WarmupState,
  scene: Object3D,
  ops: WarmupOps,
  now: () => number,
  budgetMs = WARMUP_BUDGET_MS,
): { done: number; total: number; finished: boolean } {
  const start = now();
  const found = newWork(scene, s.seenMaterials, s.seenTextures);
  if (found.materials.length) {
    ops.compileScene();
    for (const m of found.materials) {
      s.seenMaterials.add(m);
      for (const p of ops.programsOf(m)) {
        // Materials that compile to the same program share it: one to finish.
        if (s.seenPrograms.has(p.id)) continue;
        s.seenPrograms.add(p.id);
        s.programs.push(p);
      }
    }
  }
  for (const t of found.textures) {
    s.seenTextures.add(t);
    s.textures.push(t);
  }
  let worked = false;
  const hasTime = () => !worked || now() - start < budgetMs;
  while (s.textures.length && hasTime()) {
    ops.initTexture(s.textures.shift() as Texture);
    s.done += 1;
    worked = true;
  }
  // Programs whose driver is still compiling wait for a later frame: their first use would block.
  const waiting: WarmupState['programs'] = [];
  for (const p of s.programs) {
    if (hasTime() && p.ready()) {
      p.finish();
      s.done += 1;
      worked = true;
    } else waiting.push(p);
  }
  s.programs = waiting;
  const idle = found.materials.length === 0 && found.textures.length === 0;
  const empty = s.textures.length === 0 && s.programs.length === 0;
  s.quiet = idle && empty ? s.quiet + 1 : 0;
  return {
    done: s.done,
    total: s.done + s.textures.length + s.programs.length,
    finished: s.quiet >= WARMUP_QUIET_STEPS,
  };
}
