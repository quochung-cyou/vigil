import {
  BoxGeometry,
  Group,
  InstancedMesh,
  Mesh,
  MeshBasicMaterial,
  SkinnedMesh,
  SphereGeometry,
} from 'three';
import { describe, expect, it } from 'vitest';
import { categoryOf, sceneStatsRequested, sceneTriangles, statsRows } from './sceneStats';

const mat = new MeshBasicMaterial();

describe('sceneTriangles', () => {
  it('attributes meshes to the nearest tagged ancestor and counts casters', () => {
    const root = new Group();
    const sofa = new Group();
    sofa.userData.statsCategory = 'furniture:Sofa';
    const cushion = new Mesh(new BoxGeometry(), mat);
    cushion.castShadow = true;
    sofa.add(cushion);
    root.add(sofa);
    root.add(new Mesh(new BoxGeometry(), mat));
    const s = sceneTriangles(root);
    expect(s.get('furniture:Sofa')).toEqual({ meshes: 1, tris: 12, casterTris: 12 });
    expect(s.get('untagged:BoxGeometry')).toEqual({ meshes: 1, tris: 12, casterTris: 0 });
  });

  it('skips hidden subtrees, counts instances and people on their own', () => {
    const root = new Group();
    const hidden = new Mesh(new BoxGeometry(), mat);
    hidden.visible = false;
    root.add(hidden);
    const inst = new InstancedMesh(new BoxGeometry(), mat, 5);
    inst.userData.statsCategory = 'walls';
    root.add(inst);
    const tagged = new Group();
    tagged.userData.statsCategory = 'actors';
    tagged.add(new SkinnedMesh(new BoxGeometry(), mat));
    root.add(tagged);
    const s = sceneTriangles(root);
    expect(s.get('walls')?.tris).toBe(60);
    expect(s.get('people')?.tris).toBe(12);
    expect(s.has('actors')).toBe(false);
    expect(s.has('untagged:BoxGeometry')).toBe(false);
  });

  it('expands a merged batch into its sources’ categories', () => {
    const batch = new Mesh(new SphereGeometry(1, 8, 6), mat);
    batch.userData.statsBreakdown = new Map([
      ['furniture:Plant', 70],
      ['furniture:Bed', 10],
    ]);
    const s = sceneTriangles(batch);
    expect(s.get('furniture:Plant')?.tris).toBe(70);
    expect(s.get('furniture:Bed')?.tris).toBe(10);
  });
});

describe('statsRows', () => {
  it('sorts by triangles with a total first', () => {
    const rows = statsRows(
      new Map([
        ['a', { meshes: 1, tris: 5, casterTris: 0 }],
        ['b', { meshes: 2, tris: 9, casterTris: 9 }],
      ]),
    );
    expect(rows.map(([k]) => k)).toEqual(['total', 'b', 'a']);
    expect(rows[0]?.[1]).toEqual({ meshes: 3, tris: 14, casterTris: 9 });
  });
});

describe('categoryOf and sceneStatsRequested', () => {
  it('finds the nearest category and reads the opt-in flag', () => {
    const g = new Group();
    g.userData.statsCategory = 'floors';
    const m = new Mesh(new BoxGeometry(), mat);
    g.add(m);
    expect(categoryOf(m)).toBe('floors');
    expect(categoryOf(new Mesh())).toBeNull();
    expect(sceneStatsRequested('#/wing?speed=16&sceneStats=1', '')).toBe(true);
    expect(sceneStatsRequested('#/wing', '?sceneStats=1')).toBe(true);
    expect(sceneStatsRequested('#/wing?speed=16', '')).toBe(false);
  });
});
