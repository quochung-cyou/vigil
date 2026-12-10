/**
 * Shaders for a person drawn as points, skinned on the GPU with the
 * person's own bones (three.js's skinning chunks, so the points follow the
 * same pose as the mesh exactly), and for the skeleton overlay.
 *
 * Body points: opaque round dots sized in metres, so the body reads as a
 * surface at any distance and stays a cloud up close. Shading:
 * - a soft key light from above the viewer, on the skinned normal;
 * - depth: points in front of the body's centre plane brighter, those
 *   behind darker, so the cloud keeps its volume without any texture;
 * - a rim at grazing angles pushed past the bloom threshold, the subtle
 *   glow along the silhouette (high tier; elsewhere it only brightens).
 *
 * Skeleton: soft dots drawn over everything (no depth test), so the pose
 * reads through the blanket and the body, as tracking overlays do.
 *
 * Every material shares one viewport uniform, written once per frame by
 * whichever figure runs first. Materials are per role colour, built once and
 * shared by every figure; per-figure state lives on the objects.
 */
import { Color, ShaderMaterial, type IUniform } from 'three';

/** Drawing-buffer height, px, before the first frame sets it (each canvas sets its own) [D]. */
export const DEFAULT_VIEWPORT_H = 1000;

const BODY_VERTEX = /* glsl */ `
  #include <common>
  #include <skinning_pars_vertex>
  uniform float uViewportH;
  uniform float uSize;
  uniform float uMinPx;
  uniform float uHide;
  attribute float aSeed;
  varying float vShade;
  varying float vRim;
  void main() {
    #include <skinbase_vertex>
    #include <beginnormal_vertex>
    #include <skinnormal_vertex>
    #include <begin_vertex>
    #include <skinning_vertex>
    vec4 mv = modelViewMatrix * vec4(transformed, 1.0);
    gl_Position = projectionMatrix * mv;
    vec3 n = normalize(normalMatrix * objectNormal);
    vec3 v = isOrthographic ? vec3(0.0, 0.0, 1.0) : normalize(-mv.xyz);
    float facing = dot(n, v);
    // Key light above and to the left of the viewer, in view space [D].
    float key = 0.38 + 0.62 * max(dot(n, normalize(vec3(-0.35, 0.8, 0.5))), 0.0);
    // Depth relative to the figure's origin (the pelvis on its support), metres.
    float ref = -(modelViewMatrix * vec4(0.0, 0.0, 0.0, 1.0)).z;
    float depth = clamp(1.0 - 1.1 * (-mv.z - ref), 0.55, 1.25);
    vShade = key * depth * (facing < 0.0 ? 0.55 : 1.0);
    vRim = pow(1.0 - clamp(facing, 0.0, 1.0), 3.0);
    float pxPerM = projectionMatrix[1][1] * 0.5 * uViewportH;
    float px = uSize * (0.85 + 0.3 * aSeed) * (isOrthographic ? pxPerM : pxPerM / max(0.05, -mv.z));
    // Far away the dots would shrink below a pixel and the body would vanish: they never get
    // smaller than uMinPx, so a distant figure closes into a solid silhouette instead.
    gl_PointSize = clamp(max(px, uMinPx), 1.0, 28.0);
    // Warm-up draw: every vertex outside the clip volume, so buffers upload but nothing shows.
    if (uHide > 0.5) gl_Position = vec4(2.0, 2.0, 2.0, 1.0);
  }
`;

const BODY_FRAGMENT = /* glsl */ `
  uniform vec3 uColor;
  uniform vec3 uRimColor;
  varying float vShade;
  varying float vRim;
  void main() {
    vec2 c = gl_PointCoord - 0.5;
    float d2 = dot(c, c);
    if (d2 > 0.25) discard;
    float core = 1.0 - 0.3 * smoothstep(0.0, 0.25, d2);
    gl_FragColor = vec4(uColor * vShade * core + uRimColor * vRim, 1.0);
  }
`;

const SKELETON_VERTEX = /* glsl */ `
  #include <common>
  #include <skinning_pars_vertex>
  uniform float uViewportH;
  uniform float uHide;
  attribute float aSize;
  varying float vJoint;
  void main() {
    #include <skinbase_vertex>
    #include <begin_vertex>
    #include <skinning_vertex>
    vec4 mv = modelViewMatrix * vec4(transformed, 1.0);
    gl_Position = projectionMatrix * mv;
    float pxPerM = projectionMatrix[1][1] * 0.5 * uViewportH;
    float px = aSize * (isOrthographic ? pxPerM : pxPerM / max(0.05, -mv.z));
    gl_PointSize = clamp(px, 2.0, 40.0);
    vJoint = aSize > 0.03 ? 1.0 : 0.0;
    if (uHide > 0.5) gl_Position = vec4(2.0, 2.0, 2.0, 1.0);
  }
`;

const SKELETON_FRAGMENT = /* glsl */ `
  uniform vec3 uColor;
  uniform vec3 uJointColor;
  varying float vJoint;
  void main() {
    vec2 c = gl_PointCoord - 0.5;
    float d = length(c);
    if (d > 0.5) discard;
    // Joints: a bright core inside a darker ring, legible on light and dark surfaces.
    vec3 col = vJoint > 0.5 ? mix(uJointColor, uColor * 0.45, smoothstep(0.26, 0.34, d)) : uColor;
    float a = smoothstep(0.5, 0.36, d);
    gl_FragColor = vec4(col, a);
  }
`;

export interface BodyPointsUniforms {
  uViewportH: IUniform<number>;
  /** Mean dot diameter, m (set per figure from the sampled area and the points drawn). */
  uSize: IUniform<number>;
  /** Smallest dot on screen, drawing-buffer px (MIN_DOT_PX × device pixel ratio). */
  uMinPx: IUniform<number>;
  uHide: IUniform<number>;
  uColor: IUniform<Color>;
  uRimColor: IUniform<Color>;
}

/**
 * Smallest body dot, CSS px [D]. At the overview distance a 16,000-point
 * figure is about 40 px tall and its 1 cm dots would be a third of a pixel
 * each, so the body faded to specks; at 2.2 px they close into a silhouette
 * while close-up sizes (5–12 px) are unchanged.
 */
export const MIN_DOT_PX = 2.2;

export type BodyPointsMaterial = ShaderMaterial & { uniforms: BodyPointsUniforms };

/**
 * One figure's body material. The program is shared by every figure (same
 * shaders and defines); the uniforms (size, hide, colour) are its own.
 */
export function createBodyPointsMaterial(color: string, rimGlow: number): BodyPointsMaterial {
  const base = new Color(color);
  const uniforms: BodyPointsUniforms = {
    uViewportH: { value: DEFAULT_VIEWPORT_H },
    uSize: { value: 0.012 },
    uMinPx: { value: MIN_DOT_PX },
    uHide: { value: 0 },
    uColor: { value: base },
    uRimColor: { value: base.clone().lerp(new Color('#ffffff'), 0.45).multiplyScalar(rimGlow) },
  };
  const m = new ShaderMaterial({
    name: 'BodyPoints',
    uniforms: uniforms as unknown as Record<string, IUniform>,
    vertexShader: BODY_VERTEX,
    fragmentShader: BODY_FRAGMENT,
  });
  return Object.assign(m, { uniforms });
}

export interface SkeletonUniforms {
  uViewportH: IUniform<number>;
  uHide: IUniform<number>;
  uColor: IUniform<Color>;
  uJointColor: IUniform<Color>;
}

export type SkeletonMaterial = ShaderMaterial & { uniforms: SkeletonUniforms };

export function createSkeletonMaterial(color: string, jointColor: string): SkeletonMaterial {
  const uniforms: SkeletonUniforms = {
    uViewportH: { value: DEFAULT_VIEWPORT_H },
    uHide: { value: 0 },
    uColor: { value: new Color(color) },
    uJointColor: { value: new Color(jointColor) },
  };
  const m = new ShaderMaterial({
    name: 'SkeletonPoints',
    uniforms: uniforms as unknown as Record<string, IUniform>,
    vertexShader: SKELETON_VERTEX,
    fragmentShader: SKELETON_FRAGMENT,
    transparent: true,
    depthTest: false,
    depthWrite: false,
  });
  return Object.assign(m, { uniforms });
}
