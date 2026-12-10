/** Helpers over a loaded hardware CAD scene and its manifest entry. */
import { Mesh, type Material, type Object3D } from 'three';
import type { AsmPart } from '@/data/contract';
import { supplyLabel, type CadDevice } from '@/data/hardware/cad';

/** CAD palette materials the cutaway opens (the printed shells and the bumper). */
export const CUTAWAY_MATERIALS = ['shell', 'bumper'];

/** The named materials of a loaded CAD scene (each glTF material is one shared instance). */
export function cadMaterials(scene: Object3D, names: readonly string[]): Material[] {
  const found = new Map<string, Material>();
  scene.traverse((o) => {
    if (!(o instanceof Mesh)) return;
    const mats = (Array.isArray(o.material) ? o.material : [o.material]) as Material[];
    for (const m of mats) if (names.includes(m.name)) found.set(m.uuid, m);
  });
  return [...found.values()];
}

/** A part label's hover line: how the part is supplied and, for a printed part, whether it prints. */
export function partCaption(part: AsmPart, cad: CadDevice): string {
  const c = cad.parts[part.id];
  if (!c) return supplyLabel(part.supply);
  const bits = [supplyLabel(c.supply)];
  if (c.print) {
    bits.push(c.print.fitsBed ? 'one print' : `${c.print.segments} printed segments`);
    if (c.print.supports) bits.push('printed on supports');
  }
  return bits.join(' · ');
}
