/**
 * One body, two implementations: vigil-body (Rust: the IR camera renderer
 * and the perception labels) and the website (three.js) must put every
 * vertex in the same place for the same recorded pose.
 *
 * The fixture is written by `vigil_body fixture` (code/crates/vigil-body;
 * `--check` verifies it is current): poses of every character (still clips,
 * seated leg IK, a walk past one cycle, walker arm IK, a cross-fade) with
 * vigil-body's skinned positions of sampled body vertices. Here three.js
 * loads the same .glb files the site serves, applies each pose with
 * `createBodyPoser` (what HumanFigure does), skins the same vertices and
 * compares, in the simulator frame. BODY_POSE_TOL (m) overrides the 1 mm
 * tolerance, to see the actual error.
 */
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { Vector3 } from 'three';
import { GLTFLoader } from 'three/examples/jsm/loaders/GLTFLoader.js';
import { MeshoptDecoder } from 'three/examples/jsm/libs/meshopt_decoder.module.js';
import { clone as cloneSkinned } from 'three/examples/jsm/utils/SkeletonUtils.js';
import { BREATH_REF_M, createBodyPoser, wrapClipTime } from '../src/scene/people/human/bodyPose.ts';
import { CHARACTER_IDS, supportLift } from '../src/scene/people/human/humanManifest.ts';
import { PROBE_M, drapeDuvet } from '../src/scene/people/human/duvet.ts';
import { characterFor, clipForPerson, figureYaw } from '../src/scene/people/human/humanRig.ts';

const WEB = join(dirname(fileURLToPath(import.meta.url)), '..');
const FIXTURE = join(WEB, 'src/scene/people/human/bodyPose.fixture.json');
const fixture = JSON.parse(readFileSync(FIXTURE, 'utf8'));
const TOL = Number(process.env.BODY_POSE_TOL ?? 1e-3);

/** The .glb with its images, textures and texture references removed (geometry, skin and clips only). */
export function withoutTextures(glb) {
  const jsonLen = glb.readUInt32LE(12);
  const json = JSON.parse(glb.subarray(20, 20 + jsonLen).toString('utf8'));
  delete json.images;
  delete json.textures;
  delete json.samplers;
  for (const m of json.materials ?? []) {
    if (m.pbrMetallicRoughness) {
      delete m.pbrMetallicRoughness.baseColorTexture;
      delete m.pbrMetallicRoughness.metallicRoughnessTexture;
    }
    delete m.normalTexture;
    delete m.occlusionTexture;
    delete m.emissiveTexture;
  }
  for (const key of ['extensionsUsed', 'extensionsRequired'])
    if (json[key]) json[key] = json[key].filter((e) => e !== 'EXT_texture_webp');
  let text = JSON.stringify(json);
  while (Buffer.byteLength(text) % 4 !== 0) text += ' ';
  const jsonChunk = Buffer.from(text, 'utf8');
  const bin = glb.subarray(20 + jsonLen);
  const out = Buffer.alloc(20 + jsonChunk.length + bin.length);
  glb.copy(out, 0, 0, 12);
  out.writeUInt32LE(out.length, 8);
  out.writeUInt32LE(jsonChunk.length, 12);
  out.writeUInt32LE(0x4e4f534a, 16);
  jsonChunk.copy(out, 20);
  bin.copy(out, 20 + jsonChunk.length);
  return out.buffer.slice(out.byteOffset, out.byteOffset + out.length);
}

const loaded = new Map();
function load(character) {
  let p = loaded.get(character);
  if (!p) {
    const bytes = withoutTextures(readFileSync(join(WEB, 'public/humans', `${character}.glb`)));
    // The served humans are meshopt-packed: decode them as the site does.
    p = MeshoptDecoder.ready
      .then(() => new GLTFLoader().setMeshoptDecoder(MeshoptDecoder).parseAsync(bytes, ''))
      .then((g) => ({ scene: g.scene, clips: g.animations }));
    loaded.set(character, p);
  }
  return p;
}

/** three.js's skinned positions of the fixture's vertices, in the simulator frame. */
async function skinWithThree(e) {
  const { scene, clips } = await load(e.character);
  const root = cloneSkinned(scene);
  const poser = createBodyPoser(root, clips);
  const body = e.person.body;
  // The breathing support lift, by the page's own rule (vigil-body applied it in evaluate).
  const lift = supportLift(e.character, body.layers, body.breathChestM, body.breathAbdomenM);
  root.position.set(e.person.position[0], e.person.supportHeightM + lift, -e.person.position[1]);
  root.rotation.y = figureYaw(body.yawRad);
  root.scale.setScalar(body.scale);
  poser.apply(body);
  root.updateMatrixWorld(true);
  let mesh = null;
  root.traverse((o) => {
    if (o.isSkinnedMesh && o.geometry.attributes.position?.count === e.baseVertexCount) mesh = o;
  });
  if (!mesh) throw new Error(`${e.character}: no body mesh with ${e.baseVertexCount} vertices`);
  const v = new Vector3();
  return e.vertexIndices.map((i) => {
    mesh.getVertexPosition(i, v);
    v.applyMatrix4(mesh.matrixWorld);
    return [v.x, -v.z, v.y];
  });
}

describe('one body: the website poses vertices where vigil-body does', () => {
  it('covers every character and pose kind', () => {
    const chars = new Set(fixture.entries.map((e) => e.character));
    expect([...chars].sort()).toEqual([...CHARACTER_IDS].sort());
    expect(fixture.entries.some((e) => (e.person.body.overrides ?? []).length > 0)).toBe(true);
    expect(fixture.entries.some((e) => e.person.body.layers.length > 1)).toBe(true);
    expect(
      fixture.entries.some(
        (e) => e.person.body.breathChestM > 0 && e.person.body.breathAbdomenM > 0,
      ),
    ).toBe(true);
  });

  it('breathes by the same morph targets at the same scale as vigil-body', () => {
    // The fixture carries the f32 value (0.01 to 9 decimals).
    expect(BREATH_REF_M).toBeCloseTo(fixture.breathRefM, 9);
  });

  it('picks, for every person, the character vigil-body picked', () => {
    for (const e of fixture.entries) {
      expect(characterFor(e.person.id, e.person.role)).toBe(e.character);
    }
  });

  it('picks, for every still pose, the clip vigil-body picked (lying side included)', () => {
    for (const e of fixture.entries) {
      const body = e.person.body;
      if (body.layers.length !== 1 || (body.overrides ?? []).length > 0) continue;
      if (e.case.startsWith('walking')) continue;
      expect(clipForPerson(e.person.truthState, e.person.role, e.person.lyingSide)).toBe(body.layers[0].clip);
    }
  });

  for (const e of fixture.entries) {
    it(`${e.character}: ${e.case}`, async () => {
      const ours = await skinWithThree(e);
      let worst = 0;
      ours.forEach((p, k) => {
        const q = e.vertices[k];
        worst = Math.max(worst, Math.hypot(p[0] - q[0], p[1] - q[1], p[2] - q[2]));
      });
      // f32 on both sides; the two slerp formulations differ only in rounding.
      expect(worst).toBeLessThan(TOL);
    });
  }
});

/** Every opaque skin point (simulator frame, flat) and the shoulder and hip joints,
 *  of an entry's body at the given breathing excursions, support lift included. */
async function opaqueBody(e, chestM, abdomenM) {
  const { scene, clips } = await load(e.character);
  const root = cloneSkinned(scene);
  const poser = createBodyPoser(root, clips);
  const body = { ...e.person.body, breathChestM: chestM, breathAbdomenM: abdomenM };
  const lift = supportLift(e.character, body.layers, chestM, abdomenM);
  root.position.set(e.person.position[0], e.person.supportHeightM + lift, -e.person.position[1]);
  root.rotation.y = figureYaw(body.yawRad);
  root.scale.setScalar(body.scale);
  poser.apply(body);
  root.updateMatrixWorld(true);
  const pts = [];
  const v = new Vector3();
  root.traverse((o) => {
    // vigil-body drapes over the opaque parts (glTF alphaMode MASK → three's alphaTest).
    if (!o.isSkinnedMesh || (o.material.alphaTest ?? 0) > 0) return;
    for (let i = 0; i < o.geometry.attributes.position.count; i++) {
      o.getVertexPosition(i, v);
      v.applyMatrix4(o.matrixWorld);
      pts.push(v.x, -v.z, v.y);
    }
  });
  const joint = (name) => {
    let p = null;
    root.traverse((o) => {
      if (o.isBone && o.name === name) p = o.getWorldPosition(new Vector3());
    });
    if (!p) throw new Error(`${e.character}: no bone ${name}`);
    return [p.x, -p.z];
  };
  return {
    skin: pts,
    shoulders: [joint('upperarm_l'), joint('upperarm_r')],
    hips: [joint('thigh_l'), joint('thigh_r')],
  };
}

// Heights within 3 mm (a skin point near a grid cell's edge may land in the
// neighbouring cell on one side; the cloth's smoothing keeps that small), the
// breathing fields within 0.25 (2.5 mm at the 1 cm probe).
const DUVET_TOL_M = 0.003;
const DUVET_FIELD_TOL = 0.25;

describe('one duvet: the website drapes the duvet where vigil-body does', () => {
  const inBed = fixture.entries.filter((e) => e.duvet);
  it('covers the in-bed poses of every character', () => {
    expect(new Set(inBed.map((e) => e.character)).size).toBe(CHARACTER_IDS.length);
    expect(inBed.some((e) => e.person.lyingSide === 'Prone')).toBe(true);
  });
  for (const e of inBed) {
    it(`${e.character}: ${e.case}`, async () => {
      const d = e.duvet;
      const bodies = new Map();
      const bodyAt = (c, a) => bodies.get(`${c},${a}`);
      for (const [c, a] of [[0, 0], [PROBE_M, 0], [0, PROBE_M]]) bodies.set(`${c},${a}`, await opaqueBody(e, c, a));
      const ours = drapeDuvet(d.bed, d.cover, bodyAt);
      expect([ours.grid.nu, ours.grid.nv]).toEqual([d.nu, d.nv]);
      expect(ours.grid.u0).toBeCloseTo(d.u0, 2);
      let worst = 0;
      let worstField = 0;
      d.nodes.forEach((n, k) => {
        worst = Math.max(worst, Math.abs(ours.heights[n] - d.heights[k]));
        worstField = Math.max(worstField, Math.abs(ours.fieldChest[n] - d.fieldChest[k]), Math.abs(ours.fieldAbdomen[n] - d.fieldAbdomen[k]));
      });
      expect(worst).toBeLessThan(DUVET_TOL_M);
      expect(worstField).toBeLessThan(DUVET_FIELD_TOL);
    });
  }
});

describe('walk times', () => {
  it('wrap into the key span', () => {
    expect(wrapClipTime(3.7, 0, 1.3)).toBeCloseTo(3.7 - 2 * 1.3, 6);
    expect(wrapClipTime(-0.1, 0, 1.3)).toBeCloseTo(1.2, 6);
    expect(wrapClipTime(5, 0.2, 0.2)).toBe(0.2);
  });
});
