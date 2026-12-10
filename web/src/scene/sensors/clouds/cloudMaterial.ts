/**
 * Shader for a measured point cloud read straight from its records: the
 * position attribute is the record's three int16 steps (the object matrix
 * turns them into scene coordinates: R · T(origin) · S(unitM)), the fourth
 * int16 carries the class and intensity bytes.
 *
 * Each dot is one measurement's footprint: its range from the sensor times
 * the sensor's angular point spacing. Shading follows the range (near the
 * sensor brighter) and the sensor's own return (intensity), so the room
 * keeps its depth without any texture; the person class takes the warm
 * accent; with class colours on, every class its own hue.
 */
import { Color, ShaderMaterial, Vector3, type IUniform } from 'three';
import { DEFAULT_VIEWPORT_H } from '@/scene/people/points/bodyPointsMaterial';
import { MAX_CLASSES, MEASURED_PERSON, ROOM_TONE } from './cloudStyle';

const VERTEX = /* glsl */ `
  uniform float uViewportH;
  uniform float uPitch;
  uniform vec3 uSensor;
  uniform float uHide;
  uniform float uClasses;
  uniform float uPersonClass;
  uniform vec3 uTone;
  uniform vec3 uPerson;
  uniform vec3 uClassColor[${MAX_CLASSES}];
  attribute float aRec;
  varying vec3 vColor;
  void main() {
    vec4 world = modelMatrix * vec4(position, 1.0);
    vec4 mv = viewMatrix * world;
    gl_Position = projectionMatrix * mv;
    float w = aRec < 0.0 ? aRec + 65536.0 : aRec;
    float intensity = floor(w / 256.0);
    float cls = w - 256.0 * intensity;
    float range = distance(world.xyz, uSensor);
    float shade = clamp(1.18 - 0.11 * range, 0.42, 1.12) * (0.62 + 0.38 * intensity / 255.0);
    int ci = int(clamp(cls, 0.0, ${MAX_CLASSES - 1}.0) + 0.5);
    vec3 base = uClasses > 0.5 ? uClassColor[ci] : uTone;
    if (abs(cls - uPersonClass) < 0.5) base = uPerson;
    vColor = base * shade;
    float pxPerM = projectionMatrix[1][1] * 0.5 * uViewportH;
    float size = max(0.004, 1.25 * range * uPitch);
    gl_PointSize = clamp(size * (isOrthographic ? pxPerM : pxPerM / max(0.05, -mv.z)), 1.0, 18.0);
    if (uHide > 0.5) gl_Position = vec4(2.0, 2.0, 2.0, 1.0);
  }
`;

const FRAGMENT = /* glsl */ `
  varying vec3 vColor;
  void main() {
    vec2 c = gl_PointCoord - 0.5;
    if (dot(c, c) > 0.25) discard;
    gl_FragColor = vec4(vColor, 1.0);
  }
`;

export interface CloudUniforms {
  uViewportH: IUniform<number>;
  uPitch: IUniform<number>;
  uSensor: IUniform<Vector3>;
  uHide: IUniform<number>;
  uClasses: IUniform<number>;
  uPersonClass: IUniform<number>;
  uTone: IUniform<Color>;
  uPerson: IUniform<Color>;
  uClassColor: IUniform<Color[]>;
}

export type CloudMaterial = ShaderMaterial & { uniforms: CloudUniforms };

export function createCloudMaterial(
  classColors: readonly string[],
  personIndex: number,
): CloudMaterial {
  const table = Array.from(
    { length: MAX_CLASSES },
    (_, i) => new Color(classColors[i] ?? '#9aa0a6'),
  );
  const uniforms: CloudUniforms = {
    uViewportH: { value: DEFAULT_VIEWPORT_H },
    uPitch: { value: 0.01 },
    uSensor: { value: new Vector3() },
    uHide: { value: 0 },
    uClasses: { value: 0 },
    uPersonClass: { value: personIndex },
    uTone: { value: new Color(ROOM_TONE) },
    uPerson: { value: new Color(MEASURED_PERSON) },
    uClassColor: { value: table },
  };
  const m = new ShaderMaterial({
    name: 'SensorCloud',
    uniforms: uniforms as unknown as Record<string, IUniform>,
    vertexShader: VERTEX,
    fragmentShader: FRAGMENT,
  });
  return Object.assign(m, { uniforms });
}
