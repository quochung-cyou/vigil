/**
 * The beds of a scene for the duvet (vigil-body `bed` and `duvet`): read from
 * the layout's furniture, and the rule for who is on a bed.
 */
import { createContext } from 'react';
import type { Furniture, PersonFrame } from '@/data/contract';
import { bedLocal, type Bed } from './duvet';

/** vigil-body bed::Bed::from_furniture: size [length, width, mattress top], headboard at local −x. */
export function bedsOf(furniture: readonly Furniture[]): Bed[] {
  return furniture
    .filter((f) => f.kind === 'Bed')
    .map((f) => ({
      center: [f.position[0], f.position[1]] as const,
      yawRad: f.yawRad,
      lengthM: f.sizeM[0],
      widthM: f.sizeM[1],
      topM: f.sizeM[2],
    }));
}

/** Sitting on its edge counts within this of the mattress, m (vigil-body duvet::on_bed). */
const EDGE_REACH_M = 0.4;

/** The index of the bed a person is on (in it, or sitting on its edge), or −1 (vigil-body duvet::on_bed). */
export function bedIndexOf(beds: readonly Bed[], p: PersonFrame): number {
  return beds.findIndex((bed) => {
    const [u, v] = bedLocal(bed, p.position[0], p.position[1]);
    const along = u >= 0 && u <= bed.lengthM;
    if (p.truthState === 'LyingInBed' || p.truthState === 'SittingInBed') return along && Math.abs(v) <= bed.widthM / 2;
    return p.truthState === 'SittingOnBedEdge' && along && Math.abs(v) <= bed.widthM / 2 + EDGE_REACH_M;
  });
}

/** The scene's beds. */
export interface BedsScene {
  beds: readonly Bed[];

}

/** No beds: figures outside an apartment scene draw no duvet. */
export const BedsContext = createContext<BedsScene>({ beds: [] });
