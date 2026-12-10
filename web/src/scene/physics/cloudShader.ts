/**
 * Glowing point sprites for the resident's point cloud. Points with a chest
 * weight rise by `uBreath` (scene metres, already exaggerated) so the chest
 * visibly breathes; a slow shimmer keeps the cloud alive when still.
 */
import { AdditiveBlending, Color, ShaderMaterial } from 'three';

const vertex = /* glsl */ `
  attribute float aWeight;
  uniform float uBreath;
  uniform float uSize;
  uniform float uPixelRatio;
  uniform float uTime;
  varying float vWeight;
  varying float vTwinkle;
  void main() {
    vec3 p = position;
    p.y += uBreath * aWeight;
    vec4 mv = modelViewMatrix * vec4(p, 1.0);
    gl_Position = projectionMatrix * mv;
    gl_PointSize = uSize * uPixelRatio * (320.0 / max(0.5, -mv.z));
    vWeight = aWeight;
    vTwinkle = 0.75 + 0.25 * sin(uTime * 2.3 + position.x * 41.0 + position.z * 29.0);
  }
`;

const fragment = /* glsl */ `
  uniform vec3 uColor;
  uniform vec3 uChest;
  uniform float uOpacity;
  varying float vWeight;
  varying float vTwinkle;
  void main() {
    vec2 c = gl_PointCoord - 0.5;
    float d = dot(c, c);
    if (d > 0.25) discard;
    float a = smoothstep(0.25, 0.0, d);
    vec3 col = mix(uColor, uChest, vWeight * 0.8);
    gl_FragColor = vec4(col * (1.4 + vWeight), a * uOpacity * vTwinkle);
  }
`;

export function createCloudMaterial(color: string, chest: string): ShaderMaterial {
  return new ShaderMaterial({
    vertexShader: vertex,
    fragmentShader: fragment,
    uniforms: {
      uColor: { value: new Color(color) },
      uChest: { value: new Color(chest) },
      uBreath: { value: 0 },
      uSize: { value: 0.03 },
      uPixelRatio: { value: 1 },
      uTime: { value: 0 },
      uOpacity: { value: 0.9 },
    },
    transparent: true,
    depthWrite: false,
    blending: AdditiveBlending,
    toneMapped: false,
  });
}
