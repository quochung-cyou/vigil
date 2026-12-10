/**
 * The radar beam to scale, from the ceiling radar's configuration
 * (data/radar/ceilingRadar): the cone is the lens's half-power beam; the
 * carrier's wavefronts are spheres around the antenna spaced one wavelength
 * apart (λ = c / 60.5 GHz ≈ 4.96 mm); the configured range points (every
 * stepLength × 2.5 mm from the start of the range) are faint rings.
 *
 * At room scale one wavelength is about a pixel, so the fronts are band
 * limited: where a wavelength covers less than ~2 pixels they fade out
 * rather than alias into a false pattern (the magnified inset shows them).
 * They drift outward slowed by uFrontRate wavelengths per second (the real
 * carrier does 60.5 × 10⁹), which the page states.
 */
import { AdditiveBlending, Color, DoubleSide, ShaderMaterial } from 'three';

const vertex = /* glsl */ `
  uniform float uLength;
  uniform float uRadius;
  varying float vAlong;
  varying float vDist;
  varying vec3 vNormalV;
  varying vec3 vViewDir;
  void main() {
    vAlong = -position.y;
    // Distance from the antenna (the apex) in metres: the cone is scaled by (radius, length, radius).
    vDist = length(vec3(position.x * uRadius, position.y * uLength, position.z * uRadius));
    vec4 mv = modelViewMatrix * vec4(position, 1.0);
    vNormalV = normalize(normalMatrix * normal);
    vViewDir = normalize(-mv.xyz);
    gl_Position = projectionMatrix * mv;
  }
`;

const fragment = /* glsl */ `
  uniform vec3 uColor;
  uniform vec3 uGateColor;
  uniform float uTime;
  uniform float uOpacity;
  uniform float uLambda;
  uniform float uFrontRate;
  uniform float uRangeStart;
  uniform float uRangeStep;
  uniform float uRangeCount;
  varying float vAlong;
  varying float vDist;
  varying vec3 vNormalV;
  varying vec3 vViewDir;
  void main() {
    float rim = 1.0 - abs(dot(normalize(vNormalV), normalize(vViewDir)));
    float fade = 1.0 - smoothstep(0.0, 1.0, vAlong);

    // Carrier wavefronts, one per wavelength, band limited to what the pixels can show.
    float phase = vDist / uLambda - uTime * uFrontRate;
    float perPixel = fwidth(phase);
    float nearest = abs(fract(phase + 0.5) - 0.5);
    float front = 1.0 - smoothstep(0.0, max(perPixel, 0.12), nearest);
    float resolved = 1.0 - smoothstep(0.25, 0.5, perPixel);
    front *= resolved;

    // The configured range points (RadarConfig): thin rings at their distances.
    float g = (vDist - uRangeStart) / uRangeStep;
    float inRange = step(-0.5, g) * step(g, uRangeCount - 0.5);
    float gateDist = abs(fract(g + 0.5) - 0.5) * uRangeStep;
    float gate = (1.0 - smoothstep(0.0, max(fwidth(vDist) * 1.2, 0.0015), gateDist)) * inRange;

    float a = (0.16 + rim * 0.6) * (0.35 + 0.65 * fade) + front * 0.32 * fade + gate * 0.22;
    vec3 c = uColor * (1.2 + front * 1.4) + uGateColor * gate;
    gl_FragColor = vec4(c, a * uOpacity);
  }
`;

export interface BeamParams {
  /** Carrier wavelength, metres. */
  lambdaM: number;
  /** Wavefront drift on screen, wavelengths per second (slowed; stated on the page). */
  frontRateHz: number;
  /** First configured range point, metres; spacing; how many. */
  rangeStartM: number;
  rangeStepM: number;
  rangeCount: number;
}

export function createBeamMaterial(color: string, p: BeamParams): ShaderMaterial {
  return new ShaderMaterial({
    vertexShader: vertex,
    fragmentShader: fragment,
    uniforms: {
      uColor: { value: new Color(color) },
      uGateColor: { value: new Color('#ffffff').multiplyScalar(0.6) },
      uTime: { value: 0 },
      uOpacity: { value: 0.55 },
      uLength: { value: 1 },
      uRadius: { value: 1 },
      uLambda: { value: p.lambdaM },
      uFrontRate: { value: p.frontRateHz },
      uRangeStart: { value: p.rangeStartM },
      uRangeStep: { value: p.rangeStepM },
      uRangeCount: { value: p.rangeCount },
    },
    transparent: true,
    depthWrite: false,
    side: DoubleSide,
    blending: AdditiveBlending,
    toneMapped: false,
  });
}
