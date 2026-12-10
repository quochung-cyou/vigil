/**
 * Shaders that reveal the robot's map as it was built: one `uNow` uniform
 * (seconds into the mapping run) decides what is shown; nothing is
 * re-uploaded per frame.
 *
 *  - Grid: two textures over the occupancy grid (state, first-seen time).
 *    A cell appears when the robot first measured it, fading in over 0.6 s;
 *    free floor is a soft tint, occupied cells (what the LiDAR hit) bright.
 *  - Points: every keyframe's LiDAR points with their measurement time;
 *    fresh points glow cyan, older ones settle into the map's colour.
 */
import {
  AdditiveBlending,
  Color,
  DataTexture,
  FloatType,
  NearestFilter,
  RedFormat,
  ShaderMaterial,
  UnsignedByteType,
} from 'three';

export function gridTextures(state: Uint8Array, time: Float32Array, w: number, h: number) {
  const s = new DataTexture(state, w, h, RedFormat, UnsignedByteType);
  s.magFilter = NearestFilter;
  s.minFilter = NearestFilter;
  s.needsUpdate = true;
  // Never-seen cells carry a time past any run.
  const t = new Float32Array(time.length);
  for (let i = 0; i < time.length; i++) {
    const v = time[i] ?? Infinity;
    t[i] = Number.isFinite(v) ? v : 1e9;
  }
  const tt = new DataTexture(t, w, h, RedFormat, FloatType);
  tt.magFilter = NearestFilter;
  tt.minFilter = NearestFilter;
  tt.needsUpdate = true;
  return { state: s, time: tt };
}

/** A material and the handle of its `uNow` uniform (set every frame). */
export interface RevealMaterial {
  material: ShaderMaterial;
  now: { value: number };
}

export function gridMaterial(
  state: DataTexture,
  time: DataTexture,
  free: string,
  occupied: string,
): RevealMaterial {
  const now = { value: 0 };
  const material = new ShaderMaterial({
    transparent: true,
    depthWrite: false,
    uniforms: {
      uState: { value: state },
      uTime: { value: time },
      uNow: now,
      uFree: { value: new Color(free) },
      uOcc: { value: new Color(occupied) },
    },
    vertexShader: /* glsl */ `
      varying vec2 vUv;
      void main() {
        vUv = uv;
        gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0);
      }`,
    fragmentShader: /* glsl */ `
      uniform sampler2D uState;
      uniform sampler2D uTime;
      uniform float uNow;
      uniform vec3 uFree;
      uniform vec3 uOcc;
      varying vec2 vUv;
      void main() {
        float s = texture2D(uState, vUv).r * 255.0;
        float t = texture2D(uTime, vUv).r;
        float a = clamp((uNow - t) / 0.6, 0.0, 1.0);
        if (s < 0.5 || a <= 0.0) discard;
        vec3 c = s > 1.5 ? uOcc : uFree;
        float alpha = s > 1.5 ? 0.95 : 0.38;
        // A brief glow when a cell first appears.
        float flash = 1.0 - clamp((uNow - t) / 1.5, 0.0, 1.0);
        gl_FragColor = vec4(c + flash * 0.25, alpha * a);
      }`,
  });
  return { material, now };
}

export function pointsMaterial(fresh: string, settled: string, pixelRatio: number): RevealMaterial {
  const now = { value: 0 };
  const material = new ShaderMaterial({
    transparent: true,
    depthWrite: false,
    blending: AdditiveBlending,
    uniforms: {
      uNow: now,
      uSize: { value: 0.045 },
      uScale: { value: 600 * pixelRatio },
      uFresh: { value: new Color(fresh) },
      uSettled: { value: new Color(settled) },
    },
    vertexShader: /* glsl */ `
      attribute float aTime;
      uniform float uNow;
      uniform float uSize;
      uniform float uScale;
      varying float vAge;
      void main() {
        vAge = uNow - aTime;
        vec4 mv = modelViewMatrix * vec4(position, 1.0);
        gl_Position = projectionMatrix * mv;
        gl_PointSize = vAge < 0.0 ? 0.0 : max(1.5, uSize * uScale / -mv.z);
      }`,
    fragmentShader: /* glsl */ `
      uniform vec3 uFresh;
      uniform vec3 uSettled;
      varying float vAge;
      void main() {
        if (vAge < 0.0) discard;
        vec2 d = gl_PointCoord - 0.5;
        float r = dot(d, d);
        if (r > 0.25) discard;
        float k = clamp(vAge / 4.0, 0.0, 1.0);
        vec3 c = mix(uFresh * 1.6, uSettled, k);
        gl_FragColor = vec4(c, (1.0 - r * 4.0) * mix(0.95, 0.35, k));
      }`,
  });
  return { material, now };
}

/**
 * The fused 3D surface (the TSDF's mesh) growing as the depth camera saw it:
 * each vertex carries its first-seen time; a fragment shows once its
 * interpolated time has passed (triangles grow in), freshly seen surface
 * glows, then settles into a lit grey.
 */
export function surfaceMaterial(fresh: string, settled: string): RevealMaterial {
  const now = { value: 0 };
  const material = new ShaderMaterial({
    transparent: true,
    uniforms: {
      uNow: now,
      uFresh: { value: new Color(fresh) },
      uSettled: { value: new Color(settled) },
    },
    vertexShader: /* glsl */ `
      attribute float aTime;
      uniform float uNow;
      varying float vAge;
      varying vec3 vNormal;
      void main() {
        vAge = uNow - aTime;
        vNormal = normalize(normalMatrix * normal);
        gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0);
      }`,
    fragmentShader: /* glsl */ `
      uniform vec3 uFresh;
      uniform vec3 uSettled;
      varying float vAge;
      varying vec3 vNormal;
      void main() {
        if (vAge < 0.0) discard;
        float light = 0.45 + 0.55 * abs(dot(normalize(vNormal), normalize(vec3(0.3, 0.8, 0.5))));
        float k = clamp(vAge / 3.0, 0.0, 1.0);
        vec3 c = mix(uFresh * 1.4, uSettled * light, k);
        gl_FragColor = vec4(c, mix(0.95, 0.85, k));
      }`,
  });
  return { material, now };
}
