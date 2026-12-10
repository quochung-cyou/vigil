/**
 * Translucent beam: brightest at the source, fading along the axis and toward
 * the cone edge, with slow travelling pulses (radar sweeps; `pulse` 0 for a
 * steady volume, e.g. a camera's field of view). Cone geometry runs along +y
 * from 0 (apex) to 1 (base) in its local frame.
 */
import { AdditiveBlending, Color, DoubleSide, ShaderMaterial } from 'three';

export function createBeamMaterial(color: string, strength = 1.2, pulse = 1): ShaderMaterial {
  return new ShaderMaterial({
    uniforms: {
      uColor: { value: new Color(color).multiplyScalar(strength) },
      uTime: { value: 0 },
      uOpacity: { value: 0.32 },
      uPulse: { value: pulse },
    },
    vertexShader: /* glsl */ `
      varying float vAlong;
      varying vec3 vNormalV;
      varying vec3 vView;
      void main() {
        vAlong = position.y;
        vec4 mv = modelViewMatrix * vec4(position, 1.0);
        vNormalV = normalize(normalMatrix * normal);
        vView = normalize(-mv.xyz);
        gl_Position = projectionMatrix * mv;
      }
    `,
    fragmentShader: /* glsl */ `
      uniform vec3 uColor;
      uniform float uTime;
      uniform float uOpacity;
      uniform float uPulse;
      varying float vAlong;
      varying vec3 vNormalV;
      varying vec3 vView;
      void main() {
        float rim = 1.0 - abs(dot(vNormalV, vView));
        float fade = pow(1.0 - vAlong, 1.4);
        float pulse = mix(1.0, 0.65 + 0.35 * sin(vAlong * 28.0 - uTime * 4.0), uPulse);
        float a = uOpacity * fade * (0.35 + 0.65 * rim) * pulse;
        gl_FragColor = vec4(uColor, a);
      }
    `,
    transparent: true,
    depthWrite: false,
    blending: AdditiveBlending,
    side: DoubleSide,
  });
}
