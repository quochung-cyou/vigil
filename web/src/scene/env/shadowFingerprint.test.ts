import {
  Bone,
  BoxGeometry,
  DirectionalLight,
  Group,
  InstancedMesh,
  Matrix4,
  Mesh,
  MeshBasicMaterial,
  Scene,
  Skeleton,
  SkinnedMesh,
} from 'three';
import { describe, expect, it } from 'vitest';
import { Fingerprint, shadowInputsChanged } from './shadowFingerprint';

function caster(): Mesh {
  const m = new Mesh(new BoxGeometry(), new MeshBasicMaterial());
  m.castShadow = true;
  return m;
}

/** A scene with a shadow light and one caster; matrices updated as the renderer would. */
function setup() {
  const scene = new Scene();
  const light = new DirectionalLight();
  light.castShadow = true;
  scene.add(light, light.target);
  const box = caster();
  const decor = new Mesh(new BoxGeometry(), new MeshBasicMaterial()); // casts no shadow
  scene.add(box, decor);
  const fp = new Fingerprint();
  const check = () => {
    scene.updateMatrixWorld();
    return shadowInputsChanged(scene, fp);
  };
  return { scene, light, box, decor, check };
}

describe('shadowInputsChanged', () => {
  it('is true the first time, then false while nothing moves', () => {
    const { check } = setup();
    expect(check()).toBe(true);
    expect(check()).toBe(false);
    expect(check()).toBe(false);
  });

  it('notices a caster moving, and settles once it stops', () => {
    const { box, check } = setup();
    check();
    box.position.x = 0.5;
    expect(check()).toBe(true);
    expect(check()).toBe(false);
  });

  it('notices a parent moving a caster', () => {
    const { scene, box, check } = setup();
    const parent = new Group();
    scene.add(parent);
    parent.add(box);
    check();
    parent.rotation.y = 0.3;
    expect(check()).toBe(true);
  });

  it('ignores objects that cast no shadow', () => {
    const { decor, check } = setup();
    check();
    decor.position.set(3, 1, 2);
    expect(check()).toBe(false);
  });

  it('notices a caster hidden or shown, and the light moving', () => {
    const { box, light, check } = setup();
    check();
    box.visible = false;
    expect(check()).toBe(true);
    box.visible = true;
    expect(check()).toBe(true);
    light.position.set(1, 5, 2);
    expect(check()).toBe(true);
  });

  it('notices edited geometry and instance matrices', () => {
    const { scene, box, check } = setup();
    check();
    box.geometry.getAttribute('position').needsUpdate = true;
    expect(check()).toBe(true);
    const inst = new InstancedMesh(new BoxGeometry(), new MeshBasicMaterial(), 4);
    inst.castShadow = true;
    scene.add(inst);
    expect(check()).toBe(true);
    expect(check()).toBe(false);
    inst.setMatrixAt(1, new Matrix4().makeTranslation(1, 0, 0));
    inst.instanceMatrix.needsUpdate = true;
    expect(check()).toBe(true);
  });

  it('notices a skinned mesh posing its bones', () => {
    const { scene, check } = setup();
    const bone = new Bone();
    const skinned = new SkinnedMesh(new BoxGeometry(), new MeshBasicMaterial());
    skinned.castShadow = true;
    skinned.add(bone);
    skinned.bind(new Skeleton([bone]));
    scene.add(skinned);
    check();
    expect(check()).toBe(false);
    bone.rotation.z = 0.4;
    expect(check()).toBe(true);
  });
});
